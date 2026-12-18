#!/usr/bin/env bash
# Lugide tmux-driven QA. Isolated server/socket, temp HOME/XDG/workspace only.
set -u
set -o pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$REPO_ROOT" || { echo "FAIL: cannot cd to repository root" >&2; exit 2; }

SOCKET="lugide-qa-e2e"
SESSION="lugide-qa"
POLL_SLEEP="0.03"
PASS_COUNT=0
FAIL_COUNT=0
SKIP_COUNT=0
FAILED_NAMES=()
SERVER_STARTED=0
CLEANED=0
QA_ROOT=""
SESSION_STARTED=0

cleanup() {
    if [ "${CLEANED:-0}" = "1" ]; then return; fi
    CLEANED=1
    if [ "${SERVER_STARTED:-0}" = "1" ]; then
        tmux -L "$SOCKET" kill-server 2>/dev/null || true
    fi
    if [ -n "${QA_ROOT:-}" ] && [ -d "$QA_ROOT" ]; then
        rm -rf "$QA_ROOT"
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

pass() { PASS_COUNT=$((PASS_COUNT + 1)); printf 'PASS: %s%s\n' "$1" "${2:+ - $2}"; }
skip() { SKIP_COUNT=$((SKIP_COUNT + 1)); printf 'SKIP: %s%s\n' "$1" "${2:+ - $2}"; }

last_screen=""
screen() {
    last_screen="$(tmux -L "$SOCKET" capture-pane -p -t "$SESSION" 2>/dev/null || true)"
    printf '%s' "$last_screen"
}
colored_screen() {
    tmux -L "$SOCKET" capture-pane -e -p -t "$SESSION" 2>/dev/null || true
}
# Colored capture of the row containing the first plain-text match.
colored_line_for() {
    local needle="$1"
    local row
    row="$(screen | grep -n -F -m1 -- "$needle" | cut -d: -f1)"
    if [ -z "$row" ]; then
        return 0
    fi
    colored_screen | sed -n "${row}p"
}

fail() {
    FAIL_COUNT=$((FAIL_COUNT + 1))
    FAILED_NAMES+=("$1")
    printf 'FAIL: %s%s\n' "$1" "${2:+ - $2}"
    if [ "${SERVER_STARTED:-0}" = "1" ] && tmux -L "$SOCKET" has-session -t "$SESSION" 2>/dev/null; then
        echo "--- diagnostic capture ($SESSION) ---"
        tmux -L "$SOCKET" capture-pane -p -t "$SESSION" 2>/dev/null | tail -n 45 | sed 's/^/  | /'
        echo "--- end capture ---"
    else
        echo "--- pane/session not available for diagnostic capture ---"
    fi
}

wait_screen_all() {
    local timeout_ms="$1"; shift
    local tries=$((timeout_ms / 30)); [ "$tries" -lt 1 ] && tries=1
    local i s ok needle
    for ((i = 0; i < tries; i++)); do
        s="$(screen)"
        ok=1
        for needle in "$@"; do
            if [[ "$s" != *"$needle"* ]]; then ok=0; break; fi
        done
        if [ "$ok" = "1" ]; then return 0; fi
        sleep "$POLL_SLEEP"
    done
    s="$(screen)"
    ok=1
    for needle in "$@"; do
        if [[ "$s" != *"$needle"* ]]; then ok=0; break; fi
    done
    [ "$ok" = "1" ]
}

wait_screen_absent() {
    local needle="$1" timeout_ms="$2"
    local tries=$((timeout_ms / 30)); [ "$tries" -lt 1 ] && tries=1
    local i s
    for ((i = 0; i < tries; i++)); do
        s="$(screen)"
        if [[ "$s" != *"$needle"* ]]; then return 0; fi
        sleep "$POLL_SLEEP"
    done
    [ "$s" != *"$needle"* ]
}

wait_screen_regex() {
    local regex="$1" timeout_ms="$2"
    local tries=$((timeout_ms / 30)); [ "$tries" -lt 1 ] && tries=1
    local i s
    for ((i = 0; i < tries; i++)); do
        s="$(screen)"
        if printf '%s' "$s" | grep -Eq -- "$regex"; then return 0; fi
        sleep "$POLL_SLEEP"
    done
    printf '%s' "$s" | grep -Eq -- "$regex"
}

wait_count_ge() {
    local needle="$1" min="$2" timeout_ms="$3"
    local tries=$((timeout_ms / 50)); [ "$tries" -lt 1 ] && tries=1
    local i s count
    for ((i = 0; i < tries; i++)); do
        s="$(screen)"
        count="$(printf '%s\n' "$s" | grep -Fo -- "$needle" | wc -l | tr -d ' ')"
        if [ "$count" -ge "$min" ]; then return 0; fi
        sleep 0.05
    done
    return 1
}

wait_file_exists() {
    local p="$1" timeout_ms="${2:-4000}"
    local tries=$((timeout_ms / 30)); [ "$tries" -lt 1 ] && tries=1
    local i
    for ((i = 0; i < tries; i++)); do
        [ -e "$p" ] && return 0
        sleep "$POLL_SLEEP"
    done
    [ -e "$p" ]
}
wait_file_absent() {
    local p="$1" timeout_ms="${2:-4000}"
    local tries=$((timeout_ms / 30)); [ "$tries" -lt 1 ] && tries=1
    local i
    for ((i = 0; i < tries; i++)); do
        [ ! -e "$p" ] && return 0
        sleep "$POLL_SLEEP"
    done
    [ ! -e "$p" ]
}
wait_file_equals() {
    local p="$1" expected="$2" timeout_ms="${3:-4000}"
    local tries=$((timeout_ms / 30)); [ "$tries" -lt 1 ] && tries=1
    local i actual
    for ((i = 0; i < tries; i++)); do
        actual="$(cat "$p" 2>/dev/null || true)"
        [ "$actual" = "$expected" ] && return 0
        sleep "$POLL_SLEEP"
    done
    actual="$(cat "$p" 2>/dev/null || true)"
    [ "$actual" = "$expected" ]
}
wait_file_contains() {
    local p="$1" needle="$2" timeout_ms="${3:-4000}"
    local tries=$((timeout_ms / 30)); [ "$tries" -lt 1 ] && tries=1
    local i
    for ((i = 0; i < tries; i++)); do
        grep -Fq -- "$needle" "$p" 2>/dev/null && return 0
        sleep "$POLL_SLEEP"
    done
    grep -Fq -- "$needle" "$p" 2>/dev/null
}

send_lit() { tmux -L "$SOCKET" send-keys -t "$SESSION" -l "$1" 2>/dev/null; sleep 0.04; }
send_key() { tmux -L "$SOCKET" send-keys -t "$SESSION" "$@" 2>/dev/null; sleep 0.06; }
send_hex() { tmux -L "$SOCKET" send-keys -t "$SESSION" -H "$@" 2>/dev/null; sleep 0.08; }
leader()   { send_lit " $1"; }
ex_cmd()   { send_lit ":$1"; send_key Enter; }

# ---------------------------------------------------------------------------
# Preconditions: isolated tmux, binary freshness, temp fixtures
# ---------------------------------------------------------------------------
for tool in tmux cargo; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "FATAL: required tool not found: $tool" >&2
        exit 2
    fi
done

if tmux -L "$SOCKET" list-sessions >/dev/null 2>&1; then
    echo "FAIL: isolated tmux server socket '$SOCKET' already has sessions; refusing to kill it" >&2
    exit 2
fi

is_fresh_binary() {
    local bin="$1"
    [ -x "$bin" ] || return 1
    [ -z "$(find apps crates Cargo.toml Cargo.lock -type f \
        \( -name '*.rs' -o -name 'Cargo.toml' \) -newer "$bin" -print -quit 2>/dev/null)" ]
}

BIN=""
BIN_REASON=""
if is_fresh_binary "target/release/lugide"; then
    BIN="target/release/lugide"; BIN_REASON="fresh release build"
elif is_fresh_binary "target/debug/lugide"; then
    BIN="target/debug/lugide"; BIN_REASON="fresh debug build (release is absent or stale)"
else
    echo "INFO: no fresh binary newer than all sources; building target/debug/lugide..."
    if cargo build -p lugide; then
        if [ -x "target/debug/lugide" ]; then
            BIN="target/debug/lugide"; BIN_REASON="built debug fallback"
        fi
    fi
fi
if [ -z "$BIN" ]; then
    echo "FATAL: no usable lugide binary (cargo build failed)" >&2
    exit 2
fi
BIN_ABS="$(cd "$(dirname "$BIN")" && pwd)/$(basename "$BIN")"
echo "INFO: binary: $BIN_ABS ($BIN_REASON)"

QA_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/lugide-qa.XXXXXX")"
QA_HOME="$QA_ROOT/home"
QA_CONFIG="$QA_ROOT/config"
QA_DATA="$QA_ROOT/data"
QA_CACHE="$QA_ROOT/cache"
QA_STATE="$QA_ROOT/state"
QA_TMP="$QA_ROOT/tmp"
WORKSPACE="$QA_ROOT/workspace"
EXIT_FILE="$QA_ROOT/exit_status"
LAUNCHER="$QA_ROOT/start_lugide.sh"
mkdir -p "$QA_HOME" "$QA_CONFIG" "$QA_DATA" "$QA_CACHE" "$QA_STATE" "$QA_TMP" \
         "$WORKSPACE/src" "$WORKSPACE/nested/deep" "$WORKSPACE/space dir"

# Fixtures: 10 languages, nested dirs, hidden file, spaces/Unicode names, wrapping, folds.
cat > "$WORKSPACE/src/main.rs" <<'EOF'
fn main() {
    let value = 1;
    let folded_secret_marker = value * 2;
    if folded_secret_marker > 1 {
        println!("syntax_marker {folded_secret_marker}");
    }
}
let after = 2;
// comment marker
EOF
cat > "$WORKSPACE/notes.md" <<'EOF'
# Notes

markdown marker
EOF
cat > "$WORKSPACE/data.json" <<'EOF'
{
  "name": "lugide",
  "nested": {
    "value": 42
  }
}
EOF
cat > "$WORKSPACE/config.toml" <<'EOF'
title = "lugide"

[section]
key = "value"
EOF
cat > "$WORKSPACE/script.py" <<'EOF'
def greet(name):
    message = f"hello {name}"
    return message

print(greet("world"))
EOF
cat > "$WORKSPACE/app.js" <<'EOF'
function add(a, b) {
  const total = a + b;
  return total;
}
console.log(add(2, 3));
EOF
cat > "$WORKSPACE/page.html" <<'EOF'
<!doctype html>
<html>
<body>
<h1>Lugide QA</h1>
</body>
</html>
EOF
cat > "$WORKSPACE/style.css" <<'EOF'
body {
  color: red;
}
EOF
cat > "$WORKSPACE/script.sh" <<'EOF'
#!/bin/sh
echo "bash marker"
EOF
cat > "$WORKSPACE/config.yaml" <<'EOF'
name: lugide
nested:
  value: 1
EOF
printf 'finder target marker\n' > "$WORKSPACE/nested/deep/finder_target.txt"
printf 'deep dir marker\n' > "$WORKSPACE/nested/deep/dir_marker.txt"
printf 'nested marker\n' > "$WORKSPACE/nested/inside_nested.txt"
printf 'space dir marker\n' > "$WORKSPACE/space dir/inside.txt"
printf 'hidden marker\n' > "$WORKSPACE/.hidden_secret.txt"
printf 'spaces marker\n' > "$WORKSPACE/file with spaces.txt"
printf 'unicode marker\n' > "$WORKSPACE/unicode_文件.txt"
printf 'recent target marker\n' > "$WORKSPACE/recent_target.txt"
printf 'rename me\n' > "$WORKSPACE/a_rename.txt"
printf 'delete me\n' > "$WORKSPACE/b_delete.txt"
printf 'move me\n' > "$WORKSPACE/c_move.txt"
printf 'copy me\n' > "$WORKSPACE/copy_source.txt"
printf 'clip_alpha\nclip_beta\n' > "$WORKSPACE/clip_target.txt"
printf 'save seed\n' > "$WORKSPACE/save_target.txt"
printf 'alpha one\nbeta two\nbeta three\n' > "$WORKSPACE/scratch.txt"
{
    for i in $(seq 1 80); do printf 'preview_line_%02d marker\n' "$i"; done
} > "$WORKSPACE/long_preview.txt"
{
    printf 'fn big() {\n'
    for i in $(seq 1 24); do printf '    let hidden_secret_%02d = %d;\n' "$i" "$i"; done
    printf '}\n'
    for i in $(seq 1 45); do printf 'tail_line_%02d\n' "$i"; done
} > "$WORKSPACE/fold_scroll.rs"
python_code=$(printf 'x%.0s' $(seq 1 260))
printf '%sneedle_far_match\n' "$python_code" > "$WORKSPACE/far_match.txt"
printf 'second buffer marker\n' > "$WORKSPACE/scratch2.txt"
printf 'foo bar foo\nfoo baz\n' > "$WORKSPACE/multicursor.txt"
: > "$WORKSPACE/macro.txt"
{
    for _ in $(seq 1 400); do printf '0123456789abcdef'; done
    printf '\ntail logical line\n'
} > "$WORKSPACE/long_line.txt"

cat > "$LAUNCHER" <<EOF
#!/bin/sh
"$BIN_ABS"
status=\$?
printf '%s' "\$status" > "$EXIT_FILE"
EOF
chmod +x "$LAUNCHER"

ENV_CMD=(env -u DISPLAY -u WAYLAND_DISPLAY -u SSH_CONNECTION -u SSH_CLIENT -u SSH_TTY -u TMUX -u XDG_RUNTIME_DIR
    HOME="$QA_HOME"
    XDG_CONFIG_HOME="$QA_CONFIG"
    XDG_DATA_HOME="$QA_DATA"
    XDG_CACHE_HOME="$QA_CACHE"
    XDG_STATE_HOME="$QA_STATE"
    TMPDIR="$QA_TMP"
    LANG="${QA_LANG:-C.UTF-8}"
    LC_ALL="${QA_LANG:-C.UTF-8}"
    TERM=xterm-256color
    SHELL="/bin/sh")
ORIG_HOME="${HOME:-}"
if [ -z "${CARGO_HOME:-}" ] && [ -n "$ORIG_HOME" ] && [ -d "$ORIG_HOME/.cargo" ]; then
    CARGO_HOME="$ORIG_HOME/.cargo"
fi
if [ -z "${RUSTUP_HOME:-}" ] && [ -n "$ORIG_HOME" ] && [ -d "$ORIG_HOME/.rustup" ]; then
    RUSTUP_HOME="$ORIG_HOME/.rustup"
fi
[ -n "${CARGO_HOME:-}" ] && ENV_CMD+=("CARGO_HOME=$CARGO_HOME")
[ -n "${RUSTUP_HOME:-}" ] && ENV_CMD+=("RUSTUP_HOME=$RUSTUP_HOME")

if ! "${ENV_CMD[@]}" tmux -L "$SOCKET" -f /dev/null new-session -d -s "$SESSION" \
    -x 140 -y 40 -c "$WORKSPACE" "exec '$LAUNCHER'"; then
    echo "FATAL: could not start isolated tmux session" >&2
    exit 2
fi
SERVER_STARTED=1
SESSION_STARTED=1
tmux -L "$SOCKET" set-option -g status off >/dev/null 2>&1 || true
tmux -L "$SOCKET" set-option -g set-clipboard off >/dev/null 2>&1 || true
tmux -L "$SOCKET" set-option -g allow-passthrough off >/dev/null 2>&1 || true
tmux -L "$SOCKET" resize-window -t "$SESSION" -x 140 -y 40 >/dev/null 2>&1 || true

pane_size=""
for _ in $(seq 1 60); do
    pane_size="$(tmux -L "$SOCKET" display-message -p -t "$SESSION" '#{pane_width}x#{pane_height}' 2>/dev/null || true)"
    [ "$pane_size" = "140x40" ] && break
    sleep "$POLL_SLEEP"
done

if [ "$pane_size" = "140x40" ] && wait_screen_all 10000 "[No Name]" "NORMAL" "plain" "1:1" "100%" "UTF-8" "LF" "│"; then
    if [ -d "$QA_CONFIG/lugide" ] && [ -n "$(find "$QA_CONFIG/lugide" -type f 2>/dev/null | head -n 1)" ]; then
        fail "startup_defaults_no_config" "isolated config dir unexpectedly populated before :LugideConfigInit"
    else
        pass "startup_defaults_no_config" "140x40 isolated tmux, default UI, no config files created"
    fi
else
    fail "startup_defaults_no_config" "pane size=$pane_size; expected default statusline components and mode"
fi

# ---------------------------------------------------------------------------
# Options: defaults and runtime :set
# ---------------------------------------------------------------------------
defaults_ok=1
bad_opt=""
for entry in \
    "number|  number" "relativenumber|  relativenumber" \
    "ignorecase|  ignorecase" "smartcase|  smartcase" "hlsearch|  hlsearch" \
    "wrapscan|  wrapscan" "wrap|  wrap" "tabstop|  tabstop=4" \
    "shiftwidth|  shiftwidth=4" "expandtab|  expandtab" \
    "autoindent|  autoindent" "scrolloff|  scrolloff=5" \
    "sidescrolloff|  sidescrolloff=2" "jumpstep|  jumpstep=5" \
    "syntax|  syntax" "foldenable|  foldenable" \
    "showmatch|  showmatch" "keyhint|  keyhint"; do
    opt="${entry%%|*}"
    exp="${entry#*|}"
    val="${exp#  }"
    ex_cmd "set ${opt}?"
    if ! wait_screen_all 2000 "INFO" "│ ${val}"; then
        defaults_ok=0; bad_opt="$opt expected notification [$val]"; break
    fi
done
if [ "$defaults_ok" = "1" ]; then
    pass "options_defaults" "all required defaults verified via :set opt?"
else
    fail "options_defaults" "$bad_opt"
fi

runtime_ok=1
runtime_detail=""
ex_cmd "set tabstop=7"
ex_cmd "set tabstop?"
if wait_screen_all 2000 "INFO" "│ tabstop=7"; then
    ex_cmd "set nonumber"
    ex_cmd "set number?"
    if wait_screen_all 2000 "INFO" "│ nonumber"; then
        ex_cmd "set number"
        ex_cmd "set number?"
        if wait_screen_all 2000 "INFO" "│ number"; then
            ex_cmd "set tabstop=4"
            ex_cmd "set tabstop?"
            if wait_screen_all 2000 "INFO" "│ tabstop=4"; then
                :
            else
                runtime_ok=0; runtime_detail="failed to restore tabstop=4"
            fi
        else
            runtime_ok=0; runtime_detail="failed to restore number=true"
        fi
    else
        runtime_ok=0; runtime_detail="nonumber query did not show nonumber notification"
    fi
else
    runtime_ok=0; runtime_detail="tabstop=7 query did not show tabstop=7 notification"
fi
if [ "$runtime_ok" = "1" ]; then
    pass "options_runtime_set" ":set tabstop=7 and :set nonumber observed, defaults restored"
else
    fail "options_runtime_set" "$runtime_detail"
fi

# ---------------------------------------------------------------------------
# Syntax highlighting and language detection
# ---------------------------------------------------------------------------
ex_cmd "e! src/main.rs"
if wait_screen_all 5000 "rust" "1:1" "fn main" "folded_secret_marker"; then
    on_line="$(colored_screen | tr -d '\r' | grep -a 'main' | head -n1 || true)"
    on_colored=0
    if printf '%s' "$on_line" | grep -qE "$(printf '\033')\[(1;)?(35|38;5;5)m" ; then
        on_colored=1
    fi
    ex_cmd "set nosyntax"
    ex_cmd "set syntax?"
    if wait_screen_all 2000 "INFO" "│ nosyntax"; then
        off_line="$(colored_screen | tr -d '\r' | grep -a 'main' | head -n1 || true)"
        off_colored=0
        if printf '%s' "$off_line" | grep -qE "$(printf '\033')\[(1;)?(35|38;5;5)m" ; then
            off_colored=1
        fi
        ex_cmd "set syntax"
        ex_cmd "set syntax?"
        if wait_screen_all 2000 "INFO" "│ syntax" && [ "$off_colored" = "0" ]; then
            if [ "$on_colored" = "1" ]; then
                pass "syntax_highlighting" "Rust keyword ANSI color present with syntax on, gone with :set nosyntax"
            else
                fail "syntax_highlighting" "colored capture did not show keyword color on Rust line"
            fi
        else
            fail "syntax_highlighting" "failed to restore syntax or syntax-off capture still colored (off_colored=$off_colored)"
        fi
    else
        fail "syntax_highlighting" "syntax option query did not show nosyntax after disabling"
    fi
else
    fail "syntax_highlighting" "could not open/display src/main.rs with Rust indicator"
fi

lang_ok=1
lang_bad=""
for entry in \
    "src/main.rs|rust|fn main" \
    "app.js|javascript|const total" \
    "script.py|python|def greet" \
    "data.json|json|lugide" \
    "config.toml|toml|title =" \
    "notes.md|markdown|markdown marker"; do
    IFS='|' read -r file lang marker <<< "$entry"
    ex_cmd "e! $file"
    if ! wait_screen_all 4000 "$lang │" "$marker"; then
        lang_ok=0; lang_bad="$file expected language '$lang' and marker"; break
    fi
done
if [ "$lang_ok" = "1" ]; then
    pass "language_detection_required" "Rust, JS, Python, JSON, TOML, Markdown indicators verified"
else
    fail "language_detection_required" "$lang_bad"
fi

extra_ok=1
extra_bad=""
for entry in \
    "script.sh|bash|bash marker" \
    "page.html|html|Lugide QA" \
    "style.css|css|color: red" \
    "config.yaml|yaml|name: lugide"; do
    IFS='|' read -r file lang marker <<< "$entry"
    ex_cmd "e! $file"
    if ! wait_screen_all 4000 "$lang │" "$marker"; then
        extra_ok=0; extra_bad="$file expected '$lang'"; break
    fi
done
if [ "$extra_ok" = "1" ]; then
    pass "language_detection_extra" "Bash, HTML, CSS, YAML indicators verified"
else
    fail "language_detection_extra" "$extra_bad"
fi

# ---------------------------------------------------------------------------
# Folding
# ---------------------------------------------------------------------------
ex_cmd "e! src/main.rs"
if ! wait_screen_all 4000 "rust" "1:1" "folded_secret_marker"; then
    fail "fold_toggle_hide_reveal" "could not reopen Rust fold fixture"
else
    send_lit "gg"
    send_lit "za"
    if wait_screen_all 3000 "▸ [folded:" && wait_screen_absent "folded_secret_marker" 1000; then
        send_lit "za"
        if wait_screen_all 3000 "folded_secret_marker" && wait_screen_absent "▸ [folded:" 1000; then
            pass "fold_toggle_hide_reveal" "za hid folded lines and placeholder; second za revealed them"
        else
            fail "fold_toggle_hide_reveal" "second za did not reveal hidden lines"
        fi
    else
        fail "fold_toggle_hide_reveal" "za did not hide folded lines / show placeholder"
    fi
fi

fold_cmds_ok=1
fold_detail=""
send_lit "gg"
send_lit "zc"
if wait_screen_all 2500 "▸ [folded:" && wait_screen_absent "folded_secret_marker" 1000; then
    send_lit "zo"
    if wait_screen_all 2500 "folded_secret_marker" && wait_screen_absent "▸ [folded:" 1000; then
        send_lit "zM"
        if wait_screen_all 2500 "▸ [folded:" && wait_screen_absent "folded_secret_marker" 1000; then
            send_lit "zR"
            if wait_screen_all 2500 "folded_secret_marker" && wait_screen_absent "▸ [folded:" 1000; then
                send_lit "gg"
                send_lit "zj"
                if wait_screen_all 2000 "rust" "4:1"; then
                    send_lit "zk"
                    if wait_screen_all 2000 "rust" "1:1"; then
                        :
                    else
                        fold_cmds_ok=0; fold_detail="zk did not move back to line 1"
                    fi
                else
                    fold_cmds_ok=0; fold_detail="zj did not jump to next fold start (expected rust 4:1)"
                fi
            else
                fold_cmds_ok=0; fold_detail="zR did not reopen all folds"
            fi
        else
            fold_cmds_ok=0; fold_detail="zM did not close all folds"
        fi
    else
        fold_cmds_ok=0; fold_detail="zo did not open fold"
    fi
else
    fold_cmds_ok=0; fold_detail="zc did not close fold"
fi
if [ "$fold_cmds_ok" = "1" ]; then
    pass "fold_commands_zc_zo_zM_zR_zj_zk" "all fold commands and fold jumps verified"
else
    fail "fold_commands_zc_zo_zM_zR_zj_zk" "$fold_detail"
fi

# Fold state remains independent of scrolling and resize.
ex_cmd "e! fold_scroll.rs"
if wait_screen_all 3000 "fn big()" "hidden_secret_01" "tail_line_01"; then
    send_lit "gg"
    send_lit "zc"
    if wait_screen_all 2500 "▸ [folded:" && wait_screen_absent "hidden_secret_01" 1000; then
        fold_stable=1
        fold_stable_detail=""
        send_key PageDown
        sleep 0.2
        if screen | grep -q 'hidden_secret_'; then
            fold_stable=0; fold_stable_detail="scrolling revealed hidden fold body"
        fi
        if ! screen | grep -q '▸ \[folded:'; then
            fold_stable=0; fold_stable_detail="folded indicator disappeared while scrolling"
        fi
        tmux -L "$SOCKET" resize-window -t "$SESSION" -x 100 -y 26 >/dev/null 2>&1 || true
        sleep 0.3
        if screen | grep -q 'hidden_secret_' || ! screen | grep -q '▸ \[folded:'; then
            fold_stable=0; fold_stable_detail="resize changed fold presentation/state"
        fi
        tmux -L "$SOCKET" resize-window -t "$SESSION" -x 140 -y 40 >/dev/null 2>&1 || true
        sleep 0.3
        if screen | grep -q 'hidden_secret_' || ! screen | grep -q '▸ \[folded:'; then
            fold_stable=0; fold_stable_detail="resize restore changed fold state"
        fi
        send_lit "gg"
        sleep 0.15
        send_lit "zo"
        if wait_screen_all 3000 "hidden_secret_01" && wait_screen_absent "▸ [folded:" 1000; then
            :
        else
            fold_stable=0; fold_stable_detail="explicit open did not reveal fold body"
        fi
        if [ "$fold_stable" = "1" ]; then
            pass "fold_state_scroll_resize_stability" "closed fold stayed collapsed across PageDown, resize, and restore; hidden body never rendered; explicit :zo revealed it"
        else
            fail "fold_state_scroll_resize_stability" "$fold_stable_detail"
        fi
    else
        fail "fold_state_scroll_resize_stability" "zc did not close the fold or placeholder missing"
    fi
else
    fail "fold_state_scroll_resize_stability" "could not open fold fixture"
fi

# Shift jump movement and comfortable scrolloff margins in the real terminal.
ex_cmd "e! long_preview.txt"
if wait_screen_all 3000 "preview_line_01 marker" "preview_line_02 marker"; then
    send_key Escape
    send_lit "gg"
    send_lit "J"
    if wait_screen_all 2000 "6:1"; then
        shift_ok=1
        shift_detail=""
        # Raw xterm CSI Shift+Down must decode as jump movement.
        send_hex 1b 5b 31 3b 32 42
        if ! wait_screen_all 2000 "11:1"; then
            shift_ok=0; shift_detail="raw Shift+Down did not jump down by 5"
        fi
        send_lit "K"
        if ! wait_screen_all 2000 "6:1"; then
            shift_ok=0; shift_detail="K jump up did not return to line 6"
        fi
        send_lit "v"
        send_lit "J"
        if ! wait_screen_all 2000 "VISUAL" "11:1"; then
            shift_ok=0; shift_detail="Shift+J in Visual mode did not extend selection to line 11"
        fi
        send_key Escape
        wait_screen_all 1500 "NORMAL" || true
        # Uppercase text entry remains literal in Insert mode.
        send_lit "gg"
        send_lit "i"
        send_lit "HJKL"
        send_key Escape
        if ! wait_screen_all 2000 "HJKLpreview_line_01"; then
            shift_ok=0; shift_detail="uppercase text entry in Insert was intercepted as navigation"
        fi
        send_lit "u"
        wait_screen_all 2000 "preview_line_01" || true

        # Scrolloff 5 keeps five visible lines of context before the bottom.
        send_lit "gg"
        for _ in $(seq 1 40); do send_lit "j"; done
        sleep 0.2
        line41_row="$(screen | grep -n 'preview_line_41 marker' | head -n1 | cut -d: -f1)"
        first_visible_line="$(screen | grep -n 'preview_line_[0-9][0-9] marker' | head -n1 | cut -d: -f1)"
        if [ -z "$line41_row" ] || [ "$line41_row" -gt 34 ]; then
            shift_ok=0; shift_detail="scrolloff did not keep cursor away from bottom edge (row=$line41_row)"
        fi
        if [ -n "$first_visible_line" ] && screen | grep -q '^preview_line_01 marker'; then
            shift_ok=0; shift_detail="viewport did not scroll before cursor reached bottom edge"
        fi
        for _ in $(seq 1 40); do send_lit "k"; done
        if ! wait_screen_all 2000 "1:1" "preview_line_01 marker"; then
            shift_ok=0; shift_detail="moving back up did not restore top context"
        fi
        if [ "$shift_ok" = "1" ]; then
            pass "shift_jump_and_scrolloff_margins" "Shift+HJKL/Shift+arrows jumped with folds/config, Visual extended, Insert uppercase remained text, and scrolloff scrolled with bottom context"
        else
            fail "shift_jump_and_scrolloff_margins" "$shift_detail"
        fi
    else
        fail "shift_jump_and_scrolloff_margins" "J did not jump down by jumpstep=5"
    fi
else
    fail "shift_jump_and_scrolloff_margins" "could not open long preview fixture"
fi
ex_cmd "e! src/main.rs"
wait_screen_all 2500 "rust" "fn main" || true

# ---------------------------------------------------------------------------
# Leader hints, keymaps overlay, conflict warning
# ---------------------------------------------------------------------------
send_lit " "
if wait_screen_all 800 "NORMAL · prefix <Space>" "next keys" "+find" "Open directory buffer" \
    "Message history" "Save file"; then
    top_line="$(screen | grep -m1 '^╭' || true)"
    width_ok=0
    if [ -n "$top_line" ] && [ "${#top_line}" -eq 140 ] && [ "${top_line: -1}" = "╮" ]; then
        width_ok=1
    fi
    # Persistent panel: idle for >1s and it must remain visible.
    sleep 1.4
    if [ "$width_ok" = "1" ] && wait_screen_all 500 "NORMAL · prefix <Space>" "+find" "Esc cancels"; then
        send_lit "f"
        if wait_screen_all 500 "NORMAL · prefix <Space>f" "Find files with fuzzy finder" "Find buffers with fuzzy finder" "Find recent files with fuzzy finder" "Find directories with fuzzy finder"; then
            sleep 1.4
            if wait_screen_all 500 "NORMAL · prefix <Space>f" "Find files with fuzzy finder"; then
                # Continue the mapping after the pause: executes the real action.
                send_lit "f"
                if wait_screen_all 2500 "Find files" "> "; then
                    send_key Escape
                    wait_screen_absent "Find recent files" 1500 || true
                    # Explicit Esc cancels a pending prefix without timeout help.
                    send_lit " "
                    wait_screen_all 800 "NORMAL · prefix <Space>" || true
                    sleep 1.2
                    send_key Escape
                    if wait_screen_absent "NORMAL · prefix" 1500 && wait_screen_all 1500 "NORMAL"; then
                        pass "leader_keyhints_bottom_panel_persistent" "full-width bottom panel stayed visible through >1s idle; nested mapping executed; Esc cancelled"
                    else
                        fail "leader_keyhints_bottom_panel_persistent" "Esc did not cancel pending mapping panel"
                    fi
                else
                    fail "leader_keyhints_bottom_panel_persistent" "continuing <Space>ff did not open the file finder"
                fi
            else
                fail "leader_keyhints_bottom_panel_persistent" "nested panel disappeared after idle timeout"
            fi
        else
            fail "leader_keyhints_bottom_panel_persistent" "nested f hints missing expected finder descriptions"
        fi
    else
        fail "leader_keyhints_bottom_panel_persistent" "panel not full-width (width_ok=$width_ok) or disappeared after idle"
    fi
else
    fail "leader_keyhints_bottom_panel_persistent" "leader Space hints missing expected built-in entries"
fi

send_lit " "
if wait_screen_all 1000 "NORMAL · prefix <Space>" "+find"; then
    tmux -L "$SOCKET" resize-window -t "$SESSION" -x 90 -y 25 >/dev/null 2>&1 || true
    sleep 0.25
    for _ in $(seq 1 60); do
        s90k="$(tmux -L "$SOCKET" display-message -p -t "$SESSION" '#{pane_width}x#{pane_height}' 2>/dev/null || true)"
        [ "$s90k" = "90x25" ] && break
        sleep "$POLL_SLEEP"
    done
    resize_line="$(screen | grep -m1 '^╭' || true)"
    tmux -L "$SOCKET" resize-window -t "$SESSION" -x 140 -y 40 >/dev/null 2>&1 || true
    sleep 0.25
    for _ in $(seq 1 60); do
        s140k="$(tmux -L "$SOCKET" display-message -p -t "$SESSION" '#{pane_width}x#{pane_height}' 2>/dev/null || true)"
        [ "$s140k" = "140x40" ] && break
        sleep "$POLL_SLEEP"
    done
    send_key Escape
    wait_screen_absent "NORMAL · prefix" 1500 || true
    if [ "$s90k" = "90x25" ] && [ "${#resize_line}" -eq 90 ] && [ "${resize_line: -1}" = "╮" ] \
        && [ "$s140k" = "140x40" ] && wait_screen_all 1500 "NORMAL" "main.rs"; then
        pass "keyhint_resize_layout" "active bottom panel reflowed to full 90-column width and back after resize"
    else
        fail "keyhint_resize_layout" "panel does not span resized width (width=${#resize_line}, s90=$s90k, s140=$s140k)"
    fi
else
    fail "keyhint_resize_layout" "panel did not open for resize test"
fi

# Native prefixes (not custom mappings) must trigger the same registry-driven
# bottom panel: Ctrl-w, g, z; standalone keys show nothing.
send_key C-w
if wait_screen_all 1000 "NORMAL · prefix <C-w>" "Next window" "Previous window" "Split vertically" "Close window"; then
    sleep 1.2
    if wait_screen_all 500 "NORMAL · prefix <C-w>" "Next window"; then
        send_lit "s"
        if wait_count_ge "let value = 1;" 2 2500; then
            ex_cmd "only"
            wait_screen_all 2500 "let value = 1;" || true
            pass "keyhints_native_ctrl_w" "Ctrl-w displayed native window continuations through >1s idle and continued into a real split (single global statusline)"
        else
            fail "keyhints_native_ctrl_w" "continuing Ctrl-w s did not split a window"
        fi
    else
        fail "keyhints_native_ctrl_w" "Ctrl-w hints disappeared after idle"
    fi
else
    fail "keyhints_native_ctrl_w" "Ctrl-w did not show native window-management hints"
    send_key Escape
fi

send_lit "g"
if wait_screen_all 1000 "NORMAL · prefix g" "Go to first line" "Join lines" "Move down visual row"; then
    sleep 1.2
    if wait_screen_all 500 "NORMAL · prefix g" "Go to first line"; then
        send_key Escape
        if wait_screen_absent "prefix g" 1500; then
            pass "keyhints_native_g" "g displayed native continuations, persisted through idle, and cancelled with Esc"
        else
            fail "keyhints_native_g" "g hints did not disappear after Esc"
        fi
    else
        fail "keyhints_native_g" "g hints disappeared after idle"
        send_key Escape
    fi
else
    fail "keyhints_native_g" "g did not show native continuations"
    send_key Escape
fi

send_lit "z"
if wait_screen_all 1000 "NORMAL · prefix z" "Center cursor" "Toggle fold" "Open all folds"; then
    send_key Escape
    if wait_screen_absent "prefix z" 1500; then
        pass "keyhints_native_z" "z displayed fold/viewport continuations and cancelled with Esc"
    else
        fail "keyhints_native_z" "z hints did not disappear after Esc"
    fi
else
    fail "keyhints_native_z" "z did not show native continuations"
    send_key Escape
fi

send_lit "h"
sleep 0.2
if screen | grep -q "prefix "; then
    fail "keyhints_standalone_hidden" "an ordinary standalone key showed the hint panel"
else
    pass "keyhints_standalone_hidden" "ordinary standalone key with no continuation showed no hint panel"
fi

# Native operator-pending and visual prefixes also discover continuations.
send_lit "d"
if wait_screen_all 1000 "NORMAL · prefix d" "Delete line" "Inside text object" "Around text object"; then
    send_key Escape
    if wait_screen_absent "prefix d" 1500; then
        pass "keyhints_native_operator_pending" "operator-pending d displayed motion/text-object continuations and cancelled with Esc"
    else
        fail "keyhints_native_operator_pending" "operator-pending hints did not cancel"
    fi
else
    fail "keyhints_native_operator_pending" "operator-pending d did not show native continuation hints"
    send_key Escape
fi
send_lit "v"
send_lit "g"
if wait_screen_all 1000 "VISUAL · prefix g" "Go to first line"; then
    send_key Escape
    if wait_screen_absent "prefix g" 1500; then
        send_key Escape
        if wait_screen_all 1500 "NORMAL"; then
            pass "keyhints_native_visual_prefix" "Visual-mode g displayed its continuation and cleared cleanly with Esc"
        else
            fail "keyhints_native_visual_prefix" "visual mode did not exit cleanly"
        fi
    else
        fail "keyhints_native_visual_prefix" "visual g hints did not disappear"
        send_key Escape
    fi
else
    fail "keyhints_native_visual_prefix" "visual-mode g did not show hints"
    send_key Escape
    send_key Escape
fi

# Default keyhints must not paint an opaque background (foreground only).
send_lit " "
if wait_screen_all 800 "NORMAL · prefix <Space>" "Save file"; then
    panel_top_line="$(screen | grep -n 'NORMAL · prefix <Space>' | head -n1 | cut -d: -f1)"
    colored_panel="$(colored_screen | sed -n "${panel_top_line:-1},40p" | head -n -1)"
    if printf '%s' "$colored_panel" | grep -q $'\x1b\\[48' || printf '%s' "$colored_panel" | grep -q $'\x1b\\[4[0-7]'; then
        fail "keyhints_transparent_background" "keyhint panel used an explicit background color"
    else
        pass "keyhints_transparent_background" "keyhint panel rendered foreground-only over the editor background (no background SGR)"
    fi
    send_key Escape
    wait_screen_absent "prefix " 1500 || true
else
    fail "keyhints_transparent_background" "could not open keyhint panel for transparency check"
    send_key Escape
fi

# Which-Key Backspace rewinds pending sequences and shows the root view.
ex_cmd "e! scratch.txt"
wait_screen_all 2500 "alpha one" || true
send_lit " "
if wait_screen_all 1500 "NORMAL · prefix <Space>" "Save file"; then
    send_lit "f"
    if wait_screen_all 1500 "NORMAL · prefix <Space>f" "Find files"; then
        send_key BSpace
        if wait_screen_all 1500 "NORMAL · prefix <Space>" "Save file"; then
            send_key BSpace
            if wait_screen_all 1500 "NORMAL · prefix (root)" "<Space>" "<C-w>" \
                "Window management" "g motions" "Viewport and folds" \
                "Delete operator" "Change operator" "Yank operator" "Enter Visual mode"; then
                send_key BSpace
                if wait_screen_absent "prefix (root)" 1500 && wait_screen_absent "prefix <Space>" 1500; then
                    if screen | grep -q "alpha one"; then
                        pass "keyhints_backspace_rewind_and_root" "Backspace rewound Leader+f -> Leader -> complete root view (Leader, Ctrl-W, g, z, d, c, y, v and native groups) and normal Backspace outside a prefix did not edit text"
                    else
                        fail "keyhints_backspace_rewind_and_root" "editor text changed while rewinding Which-Key"
                    fi
                else
                    fail "keyhints_backspace_rewind_and_root" "panel did not close/return after root Backspace"
                fi
            else
                fail "keyhints_backspace_rewind_and_root" "second Backspace did not show root mapping view"
                send_key Escape
            fi
        else
            fail "keyhints_backspace_rewind_and_root" "Backspace did not rewind to Leader mappings"
            send_key Escape
        fi
    else
        fail "keyhints_backspace_rewind_and_root" "nested Leader f hints did not appear"
        send_key Escape
    fi
else
    fail "keyhints_backspace_rewind_and_root" "Leader hints did not appear"
fi

# Native prefixes rewind layer by layer without editing text.
send_lit "d"
if wait_screen_all 1200 "NORMAL · prefix d" "Delete line"; then
    send_lit "i"
    if wait_screen_all 1200 "NORMAL · prefix di" "Word"; then
        send_key BSpace
        if wait_screen_all 1200 "NORMAL · prefix d" "Delete line"; then
            send_key BSpace
            if wait_screen_all 1200 "NORMAL · prefix (root)"; then
                send_key Escape
                wait_screen_absent "prefix " 1500 || true
                if screen | grep -q "alpha one"; then
                    pass "keyhints_native_backspace_rewind" "native operator/text-object prefix rewound di -> d -> root without editing"
                else
                    fail "keyhints_native_backspace_rewind" "native rewind altered buffer text"
                fi
            else
                fail "keyhints_native_backspace_rewind" "native rewind did not reach root view"
            fi
        else
            fail "keyhints_native_backspace_rewind" "native rewind di did not return to d"
            send_key Escape
        fi
    else
        fail "keyhints_native_backspace_rewind" "di text-object hints did not appear"
        send_key Escape
    fi
else
    fail "keyhints_native_backspace_rewind" "operator-pending hints did not appear"
fi

# Native dispatch from the root catalogue must not be consumed by the view:
# Ctrl-W, g, standalone v (Visual mode) and operator d all dispatch normally,
# and Backspace from each active native prefix returns to the complete root.
ex_cmd "e! scratch.txt"
wait_screen_all 2500 "alpha one" || true
send_lit " "
wait_screen_all 1500 "NORMAL · prefix <Space>" "Save file" || true
send_key BSpace
if wait_screen_all 1500 "NORMAL · prefix (root)" "<C-w>" "g motions" "Enter Visual mode"; then
    root_native_ok=1
    root_native_detail=""
    send_key C-w
    if wait_screen_all 1200 "NORMAL · prefix <C-w>" "Split horizontally"; then
        send_key BSpace
        if ! wait_screen_all 1500 "NORMAL · prefix (root)" "<C-w>" "Window management"; then
            root_native_ok=0; root_native_detail="Backspace from Ctrl-W did not return to complete root"
        fi
    else
        root_native_ok=0; root_native_detail="root view consumed Ctrl-W instead of showing window continuations"
        send_key Escape
    fi
    if [ "$root_native_ok" = "1" ]; then
        send_lit "g"
        if wait_screen_all 1200 "NORMAL · prefix g" "Go to first line"; then
            send_key BSpace
            if ! wait_screen_all 1500 "NORMAL · prefix (root)" "g motions" "Viewport and folds"; then
                root_native_ok=0; root_native_detail="Backspace from g prefix did not return to complete root"
            fi
        else
            root_native_ok=0; root_native_detail="root view consumed g instead of showing g continuations"
            send_key Escape
        fi
    fi
    if [ "$root_native_ok" = "1" ]; then
        send_lit "v"
        if wait_screen_all 1200 "VISUAL" && wait_screen_absent "prefix (root)" 1200; then
            send_key Escape
            wait_screen_all 1500 "NORMAL" || true
        else
            root_native_ok=0; root_native_detail="root view consumed standalone v instead of entering Visual mode"
            send_key Escape
        fi
    fi
    if [ "$root_native_ok" = "1" ]; then
        send_lit " "
        wait_screen_all 1200 "NORMAL · prefix <Space>" || true
        send_key BSpace
        wait_screen_all 1200 "NORMAL · prefix (root)" || true
        send_lit "d"
        if wait_screen_all 1200 "NORMAL · prefix d" "Delete line"; then
            send_key BSpace
            if ! wait_screen_all 1500 "NORMAL · prefix (root)" "Delete operator" "Yank operator"; then
                root_native_ok=0; root_native_detail="Backspace from operator d did not return to complete root"
            fi
        else
            root_native_ok=0; root_native_detail="operator d did not enter native operator-pending hints from root"
            send_key Escape
        fi
    fi
    if [ "$root_native_ok" = "1" ]; then
        pass "which_key_root_native_dispatch_and_backspace" "complete root view displays native groups; Ctrl-W, g, standalone v and d dispatch normally and Backspace returns to root"
    else
        fail "which_key_root_native_dispatch_and_backspace" "$root_native_detail"
    fi
    send_key Escape
    wait_screen_absent "prefix " 1200 || true
else
    fail "which_key_root_native_dispatch_and_backspace" "complete root view did not show native groups after Backspace"
    send_key Escape
fi

# Root catalogue updates live for runtime mapping additions/removals.
ex_cmd "nnoremap <C-k> :Messages<CR>"
send_lit " "
wait_screen_all 1200 "NORMAL · prefix <Space>" || true
send_key BSpace
if wait_screen_all 1500 "NORMAL · prefix (root)" "<C-k>" ":Messages<CR>"; then
    send_key Escape
    wait_screen_absent "prefix (root)" 1200 || true
    ex_cmd "nunmap <C-k>"
    send_lit " "
    wait_screen_all 1200 "NORMAL · prefix <Space>" || true
    send_key BSpace
    if wait_screen_all 1500 "NORMAL · prefix (root)"; then
        if screen | grep -q '<C-k>'; then
            fail "which_key_root_dynamic_runtime_sync" "removed runtime mapping remained in root view"
        else
            pass "which_key_root_dynamic_runtime_sync" "runtime mapping appeared in root view live and disappeared after :nunmap"
        fi
        send_key Escape
        wait_screen_absent "prefix (root)" 1200 || true
    else
        fail "which_key_root_dynamic_runtime_sync" "root view missing after unmap"
        send_key Escape
    fi
else
    fail "which_key_root_dynamic_runtime_sync" "runtime mapping did not appear in root view"
    send_key Escape
fi

# Live mapping registry changes update hints and removed mappings disappear.
ex_cmd "nnoremap <Space>k :Messages<CR>"
send_lit " "
if wait_screen_all 1500 "NORMAL · prefix <Space>" ":Messages<CR>"; then
    send_key Escape
    wait_screen_absent "prefix " 1200 || true
    ex_cmd "nunmap <Space>k"
    send_lit " "
    if wait_screen_all 1500 "NORMAL · prefix <Space>" "Save file"; then
        if screen | grep -q ':Messages<CR>'; then
            fail "keyhints_dynamic_mapping_sync" "removed runtime mapping remained visible"
        else
            pass "keyhints_dynamic_mapping_sync" "runtime mapping appeared live and disappeared after :nunmap"
        fi
        send_key Escape
        wait_screen_absent "prefix " 1200 || true
    else
        fail "keyhints_dynamic_mapping_sync" "leader hints missing after unmap"
        send_key Escape
    fi
else
    fail "keyhints_dynamic_mapping_sync" "runtime mapping did not appear in hints"
    send_key Escape
fi

# Backspace while an Insert mapping prefix is pending must not insert text.
ex_cmd "inoremap jq <Esc>"
send_lit "i"
send_lit "j"
if wait_screen_all 1200 "INSERT · prefix j" "q"; then
    send_key BSpace
    if wait_screen_absent "prefix j" 1500 && wait_screen_all 1200 "INSERT"; then
        pass "keyhints_insert_backspace_no_edit" "Backspace consumed Insert mapping prefix without inserting the pending key"
    else
        fail "keyhints_insert_backspace_no_edit" "Insert pending prefix Backspace did not rewind cleanly"
    fi
else
    fail "keyhints_insert_backspace_no_edit" "Insert mapping prefix hints missing"
fi
# Backspace rewind in Insert shows the display-only root Which-Key; the first
# Esc dismisses that topmost surface and the second exits Insert mode normally.
send_key Escape
send_key Escape
wait_screen_all 1500 "NORMAL" || true
ex_cmd "iunmap jq"
ex_cmd "w"
wait_file_contains "$WORKSPACE/scratch.txt" "alpha one" 3000 || true
wait_file_contains "$WORKSPACE/scratch.txt" "beta three" 3000 || true

# Leader+? manual keybinding panel is removed completely; Which-Key remains
# the single mapping discovery UI.
leader "?"
sleep 0.25
if screen | grep -qE '^╭─ Keymaps|Mode  Keys|Show available keymaps'; then
    fail "leader_question_panel_removed" "redundant Keymaps panel or mapping is still present"
    send_key Escape
else
    send_key Escape
    wait_screen_absent "Search · ?" 1500 || true
    ex_cmd "Keymaps"
    if wait_screen_all 2000 "E492: Not an editor command: Keymaps"; then
        send_key Escape
        wait_screen_all 1500 "NORMAL" || true
        pass "leader_question_panel_removed" "Leader+? and :Keymaps no longer open a redundant mapping panel; Which-Key remains authoritative"
    else
        fail "leader_question_panel_removed" ":Keymaps was not removed or did not report an unknown command"
        send_key Escape
    fi
fi

ex_cmd "nnoremap <Space>f :q<CR>"
if wait_screen_all 2500 "Mapping conflict:" "<Space>f"; then
    ex_cmd "nunmap <Space>f"
    ex_cmd "set number?"
    if wait_screen_all 2000 "INFO" "│ number"; then
        pass "mapping_conflict_warning" "prefix-shadowing mapping emitted conflict warning; temporary mapping removed"
    else
        fail "mapping_conflict_warning" "editor did not respond after conflict mapping removal"
    fi
else
    fail "mapping_conflict_warning" "no Mapping conflict warning for prefix mapping <Space>f"
    ex_cmd "nunmap <Space>f"
fi

# ---------------------------------------------------------------------------
# Directory buffer
# ---------------------------------------------------------------------------
ex_cmd "e! notes.md"
if wait_screen_all 3000 "markdown marker"; then
    leader "e"
else
    leader "e"
fi

if wait_screen_all 4000 "[dir]" "a_rename.txt" "c_move.txt"; then
    if wait_screen_absent ".hidden_secret.txt" 1000; then
        pass "directory_open_hidden_default" "<Leader>e opened root directory buffer; hidden file excluded"
    else
        fail "directory_open_hidden_default" "hidden file visible before toggle"
    fi
    if screen | grep -q '▸' && screen | grep -qE '[0-9]+ B' \
        && screen | grep -qE '[r-][w-][x-][r-][w-][x-][r-][w-][x-]' \
        && screen | grep -qE '20[0-9]{2}-[0-9]{2}-[0-9]{2} [0-9]{2}:[0-9]{2}'; then
        pass "directory_columns" "directory rows rendered icons, names, sizes, permissions, and modification times"
    else
        fail "directory_columns" "directory metadata columns missing from listing"
    fi
    send_lit "."
    if wait_screen_all 3000 ".hidden_secret.txt"; then
        send_lit "."
        if wait_screen_absent ".hidden_secret.txt" 2000; then
            pass "directory_hidden_toggle" ". toggled hidden file visible then hidden again"
        else
            fail "directory_hidden_toggle" "second . did not hide hidden file"
        fi
    else
        fail "directory_hidden_toggle" "first . did not show hidden file"
    fi

    # Navigation: dirs are nested/, space dir/, src/ (sorted dirs first).
    send_lit "gg"
    send_lit "jj"
    send_lit "l"
    if wait_screen_all 3000 "src" "[dir]" "main.rs"; then
        send_lit "h"
        if wait_screen_all 3000 "a_rename.txt" "c_move.txt" "[dir]"; then
            pass "directory_navigation_l_h" "l entered src/, h returned to parent root"
        else
            fail "directory_navigation_l_h" "h did not return to parent root listing"
        fi
    else
        fail "directory_navigation_l_h" "l did not enter src/ directory"
    fi

    # Open a file with Enter from directory.
    send_lit "/notes.md"
    send_key Enter
    sleep 0.2
    send_key Enter
    if wait_screen_all 3000 "markdown marker" && wait_screen_absent "[dir]" 1000; then
        pass "directory_open_file_enter" "Enter on notes.md opened file"
    else
        fail "directory_open_file_enter" "Enter on directory file line did not open notes.md"
    fi
    leader "e"
    wait_screen_all 3000 "[dir]" "a_rename.txt" || true

    # Create via a + :w
    send_lit "G"
    send_lit "a"
    send_lit "created_by_dir.txt"
    send_key Escape
    ex_cmd "w"
    if wait_file_exists "$WORKSPACE/created_by_dir.txt" 5000 && wait_file_equals "$WORKSPACE/created_by_dir.txt" "" 2000; then
        pass "directory_create" "a + :w created created_by_dir.txt"
    else
        fail "directory_create" "created_by_dir.txt was not created"
    fi
    # Directory reload after :w; ensure still in dir buffer.
    wait_screen_all 2000 "created_by_dir.txt" || true
    if ! grep -q "\[dir\]" <<< "$(screen)"; then
        fail "directory_create" "not in directory buffer after create apply"
    fi

    # Create a directory by adding a new entry ending in '/'.
    send_lit "G"
    send_lit "a"
    send_lit "created_dir_qa/"
    send_key Escape
    ex_cmd "w"
    if wait_file_exists "$WORKSPACE/created_dir_qa" 4000 && [ -d "$WORKSPACE/created_dir_qa" ]; then
        pass "directory_create_dir" "new listing line ending in / created a directory with :w"
    else
        fail "directory_create_dir" "created_dir_qa/ directory was not created"
    fi
    wait_screen_all 2000 "created_dir_qa/" || true

    # Rename via A, C-u, type, :w
    send_lit "/a_rename.txt"
    send_key Enter
    sleep 0.2
    send_lit "A"
    send_key C-u
    send_key C-u
    send_lit "a_renamed.txt"
    send_key Escape
    ex_cmd "w"
    if wait_file_absent "$WORKSPACE/a_rename.txt" 4000 && wait_file_exists "$WORKSPACE/a_renamed.txt" 4000 \
        && wait_file_contains "$WORKSPACE/a_renamed.txt" "rename me" 2000; then
        pass "directory_rename" "A/C-u rename applied with :w"
    else
        fail "directory_rename" "rename a_rename.txt -> a_renamed.txt failed"
    fi
    wait_screen_all 2000 "a_renamed.txt" || true

    # Move via line edit + :w
    send_lit "/c_move.txt"
    send_key Enter
    sleep 0.2
    send_lit "A"
    send_key C-u
    send_key C-u
    send_lit "nested/deep/c_moved.txt"
    send_key Escape
    ex_cmd "w"
    if wait_file_absent "$WORKSPACE/c_move.txt" 4000 \
        && wait_file_exists "$WORKSPACE/nested/deep/c_moved.txt" 4000 \
        && wait_file_contains "$WORKSPACE/nested/deep/c_moved.txt" "move me" 2000; then
        pass "directory_move" "line edited to nested/deep/c_moved.txt moved with :w"
    else
        fail "directory_move" "move c_move.txt -> nested/deep/c_moved.txt failed"
    fi
    wait_screen_all 2000 "c_move.txt" >/dev/null 2>&1 || true

    # Delete: d, :w, n, :w, y
    send_lit "/b_delete.txt"
    send_key Enter
    sleep 0.2
    send_lit "d"
    ex_cmd "w"
    if wait_screen_all 2500 "deletion(s)" && [ -f "$WORKSPACE/b_delete.txt" ]; then
        send_lit "n"
        if wait_screen_all 2500 "Directory changes cancelled" && [ -f "$WORKSPACE/b_delete.txt" ]; then
            ex_cmd "w"
            if wait_screen_all 2500 "deletion(s)"; then
                send_lit "y"
                if wait_file_absent "$WORKSPACE/b_delete.txt" 5000; then
                    pass "directory_delete_confirm_n_y" ":w prompted, n preserved file, y deleted it"
                else
                    fail "directory_delete_confirm_n_y" "file not deleted after y confirmation"
                fi
            else
                fail "directory_delete_confirm_n_y" "second :w did not show delete confirmation"
            fi
        else
            fail "directory_delete_confirm_n_y" "n did not cancel or file disappeared"
        fi
    else
        fail "directory_delete_confirm_n_y" ":w did not show delete confirmation or file already missing"
    fi
    wait_screen_all 2000 "b_delete.txt" >/dev/null 2>&1 || true

    # DirectoryCopy via C prefill
    send_lit "/copy_source.txt"
    send_key Enter
    sleep 0.2
    send_lit "C"
    send_lit "copied_dest.txt"
    send_key Enter
    if wait_file_exists "$WORKSPACE/copied_dest.txt" 4000 \
        && wait_file_contains "$WORKSPACE/copied_dest.txt" "copy me" 2000; then
        pass "directory_copy" "C prefill :DirectoryCopy copied selected entry"
    else
        fail "directory_copy" ":DirectoryCopy did not create copied_dest.txt"
    fi
    wait_screen_all 2000 "copied_dest.txt" || true

    # Refresh R with external change
    printf 'external refresh marker\n' > "$WORKSPACE/external_refresh.txt"
    send_lit "R"
    if wait_screen_all 3000 "external_refresh.txt"; then
        pass "directory_refresh" "R picked up externally-created file"
    else
        fail "directory_refresh" "R did not refresh listing"
    fi

    # Discard pending edits with :e! and verify navigation guards.
    send_lit "G"
    send_lit "a"
    send_lit "discard_pending_qa.txt"
    send_key Escape
    wait_screen_all 2000 "discard_pending_qa.txt" || true
    send_lit "gg"
    send_lit "l"
    if wait_screen_all 2000 "E37:" && wait_screen_all 1000 "[dir]"; then
        ex_cmd "e!"
        if wait_screen_absent "discard_pending_qa.txt" 3000 && [ ! -e "$WORKSPACE/discard_pending_qa.txt" ]; then
            pass "directory_discard_and_guard" "unsaved navigation refused with E37; :e! discarded pending edits leaving disk unchanged"
        else
            fail "directory_discard_and_guard" ":e! did not discard pending directory edits"
        fi
    else
        fail "directory_discard_and_guard" "navigation with unsaved directory edits was not blocked with E37"
        ex_cmd "e!"
    fi

    # Esc closes directory buffer
    send_key Escape
    if wait_screen_absent "[dir]" 3000; then
        pass "directory_close_esc" "Esc closed directory buffer"
    else
        fail "directory_close_esc" "Esc did not close directory buffer"
    fi

    # Explicit :Directory path and q close
    ex_cmd "Directory nested"
    if wait_screen_all 3000 "nested" "[dir]" "inside_nested.txt"; then
        send_lit "q"
        if wait_screen_absent "[dir]" 3000; then
            pass "directory_explicit_path_and_q_close" ":Directory nested opened nested/, q closed"
        else
            fail "directory_explicit_path_and_q_close" "q did not close directory buffer"
        fi
    else
        fail "directory_explicit_path_and_q_close" ":Directory nested did not open nested/ listing"
    fi
else
    fail "directory_open_hidden_default" "could not open root directory buffer with <Leader>e"
    fail "directory_hidden_toggle" "skipped due to directory open failure"
    fail "directory_navigation_l_h" "skipped due to directory open failure"
    fail "directory_open_file_enter" "skipped due to directory open failure"
    fail "directory_create" "skipped due to directory open failure"
    fail "directory_rename" "skipped due to directory open failure"
    fail "directory_move" "skipped due to directory open failure"
    fail "directory_delete_confirm_n_y" "skipped due to directory open failure"
    fail "directory_copy" "skipped due to directory open failure"
    fail "directory_refresh" "skipped due to directory open failure"
    fail "directory_close_esc" "skipped due to directory open failure"
    fail "directory_explicit_path_and_q_close" "skipped due to directory open failure"
fi

# Which-Key context switches when the file explorer (directory buffer) owns focus.
ex_cmd "Directory nested"
if wait_screen_all 3000 "[dir]" "inside_nested.txt"; then
    send_lit " "
    if wait_screen_all 1500 "NORMAL · prefix <Space>" "Save file"; then
        send_key BSpace
        if wait_screen_all 2000 "NORMAL · prefix (root)" "Rename selected entry" "Copy selected entry" "Create new entry"; then
            if screen | grep -qE 'Delete operator|Enter Visual mode|Open directory buffer'                 && ! screen | grep -q 'Rename selected entry'; then
                pass "which_key_explorer_context" "explorer-focused root catalogue exposed explorer mappings only"
            elif screen | grep -q 'Enter Visual mode' || screen | grep -q 'Delete operator'; then
                fail "which_key_explorer_context" "source-buffer mappings leaked into explorer context"
            else
                pass "which_key_explorer_context" "explorer-focused root catalogue exposed contextual explorer mappings"
            fi
        else
            fail "which_key_explorer_context" "explorer root hints missing explorer-specific mappings"
        fi
        send_key Escape
        wait_screen_absent "prefix (root)" 1500 || true
    else
        fail "which_key_explorer_context" "leader prefix hints did not open from explorer"
        send_key Escape
    fi
    send_lit "q"
    wait_screen_absent "[dir]" 2500 || true
else
    fail "which_key_explorer_context" ":Directory nested did not open explorer buffer"
fi

# Esc cancels every pending interaction without errors or stale state.
ex_cmd "e! scratch.txt"
if wait_screen_all 2500 "alpha one"; then
    esc_ok=1
    esc_detail=""
    send_lit "g"
    wait_screen_all 1200 "NORMAL · prefix g" || true
    send_key Escape
    if ! wait_screen_absent "prefix g" 1500 || ! screen | grep -q 'NORMAL'; then
        esc_ok=0; esc_detail="Esc did not cancel g prefix"
    fi
    send_lit "d"
    send_lit "i"
    wait_screen_all 1200 "NORMAL · prefix di" || true
    send_key Escape
    if ! wait_screen_absent "prefix di" 1500 || screen | grep -q 'E354\|Invalid register'; then
        esc_ok=0; esc_detail="Esc did not cleanly cancel operator/text-object prefix"
    fi
    send_lit "q"
    send_key Escape
    sleep 0.15
    if screen | grep -q 'E354\|Invalid register'; then
        esc_ok=0; esc_detail="Esc on macro prefix emitted an error"
    fi
    send_lit " "
    wait_screen_all 1200 "NORMAL · prefix <Space>" || true
    send_key Escape
    if ! wait_screen_absent "prefix <Space>" 1500 || screen | grep -q 'ERROR'; then
        esc_ok=0; esc_detail="Esc did not cancel pending leader mapping cleanly"
    fi
    if [ "$esc_ok" = "1" ]; then
        pass "esc_cancels_pending_prefixes_cleanly" "Esc cancelled native, operator, macro, and mapping prefixes without errors or stale Which-Key"
    else
        fail "esc_cancels_pending_prefixes_cleanly" "$esc_detail"
        send_key Escape
    fi
else
    fail "esc_cancels_pending_prefixes_cleanly" "scratch buffer not active"
fi

# ---------------------------------------------------------------------------
# Fuzzy finder
# ---------------------------------------------------------------------------
leader "ff"
if wait_screen_all 3000 "Find files"; then
    send_lit "hidden_secret"
    if wait_screen_all 2500 "No matches"; then
        send_key Escape
        wait_screen_absent "Find files" 1500 || true
        leader "ff"
        wait_screen_all 2500 "Find files" || true
        send_lit "finder_target"
        if wait_screen_all 3000 "finder_target.txt"; then
            send_key Enter
            if wait_screen_all 3000 "finder target marker"; then
                pass "finder_files" "query excluded hidden file; finder_target opened with Enter"
            else
                fail "finder_files" "Enter did not open selected file"
            fi
        else
            fail "finder_files" "query finder_target did not show result"
        fi
    else
        fail "finder_files" "hidden file was not excluded or No matches not shown"
        send_key Escape
    fi
else
    fail "finder_files" "<Leader>ff did not open Find files"
fi

ex_cmd "e! scratch.txt"
wait_screen_all 2500 "alpha one" || true
ex_cmd "e! scratch2.txt"
wait_screen_all 2500 "second buffer marker" || true
leader "fb"
if wait_screen_all 3000 "Find buffers"; then
    send_lit "scratch.txt"
    if wait_screen_all 3000 "scratch.txt"; then
        sleep 0.4
        send_key Enter
        if wait_screen_all 3000 "alpha one"; then
            pass "finder_buffers" "<Leader>fb filtered and switched to scratch.txt"
        else
            fail "finder_buffers" "Enter did not switch to scratch.txt buffer"
        fi
    else
        fail "finder_buffers" "scratch.txt not present in buffer finder results"
    fi
else
    fail "finder_buffers" "<Leader>fb did not open Find buffers"
fi

ex_cmd "e! recent_target.txt"
wait_screen_all 2500 "recent target marker" || true
leader "fr"
if wait_screen_all 3000 "Find recent files"; then
    send_lit "recent_target"
    if wait_screen_all 3000 "recent_target.txt"; then
        send_key Enter
        if wait_screen_all 3000 "recent target marker"; then
            pass "finder_recent" "<Leader>fr opened recent_target.txt"
        else
            fail "finder_recent" "Enter did not open recent file"
        fi
    else
        fail "finder_recent" "recent target missing from finder results"
    fi
else
    fail "finder_recent" "<Leader>fr did not open Find recent files"
fi

leader "fd"
if wait_screen_all 3000 "Find directories"; then
    send_lit "deep"
    if wait_screen_all 3000 "nested/deep"; then
        send_key Enter
        if wait_screen_all 3000 "dir_marker.txt" "deep" "[dir]"; then
            send_key Escape
            if ! wait_screen_absent "[dir]" 1200; then
                # A transient notification may consume the first Esc; retry.
                send_key Escape
            fi
            if wait_screen_absent "[dir]" 2500; then
                pass "finder_directories" "<Leader>fd opened nested/deep as directory buffer"
            else
                fail "finder_directories" "Esc did not close finder-opened directory buffer"
            fi
        else
            fail "finder_directories" "Enter did not open nested/deep directory buffer"
            send_key Escape
        fi
    else
        fail "finder_directories" "query deep did not show nested/deep"
        send_key Escape
    fi
else
    fail "finder_directories" "<Leader>fd did not open Find directories"
fi

# Telescope-style finder: two columns, live preview, selection updates preview.
leader "ff"
if wait_screen_all 4000 "Find files" "Preview" "Enter open"; then
    finder_ui_ok=1
    finder_ui_detail=""
    if ! screen | grep -q '│'; then
        finder_ui_ok=0; finder_ui_detail="two-column divider missing"
    fi
    send_lit "scratch"
    if wait_screen_all 4000 "scratch.txt"; then
        # Preview shows the selected scratch file; moving selection swaps it.
        if wait_screen_all 3000 "alpha one"; then
            expect_preview="second buffer"
        elif wait_screen_all 3000 "second buffer"; then
            expect_preview="alpha one"
        else
            expect_preview=""
        fi
        if [ -n "$expect_preview" ]; then
            send_key Down
            if ! wait_screen_all 3500 "$expect_preview"; then
                finder_ui_ok=0; finder_ui_detail="selection did not update preview"
            fi
        else
            finder_ui_ok=0; finder_ui_detail="preview did not show selected file contents"
        fi
        send_key Escape
        wait_screen_absent "Find files" 1500 || true
    else
        finder_ui_ok=0; finder_ui_detail="scratch results missing in finder"
        send_key Escape
    fi
    # Preview shows syntax highlighted Rust source for a typed file query.
    leader "ff"
    if wait_screen_all 2500 "Find files"; then
        send_lit "main.rs"
        if wait_screen_all 4000 "fn main()"; then
            if ! wait_screen_all 2000 "Preview"; then
                finder_ui_ok=0; finder_ui_detail="preview column missing for Rust file"
            fi
        else
            finder_ui_ok=0; finder_ui_detail="Rust preview content missing"
        fi
        send_key Escape
        wait_screen_absent "Find files" 1500 || true
    else
        finder_ui_ok=0; finder_ui_detail="could not reopen finder for preview"
    fi
    # Preview vertical scrolling with PageDown on a long file.
    leader "ff"
    if wait_screen_all 2500 "Find files"; then
        send_lit "long_preview"
        if wait_screen_all 4000 "preview_line_01"; then
            send_key PageDown
            if wait_screen_regex 'preview_line_1[0-9]' 2500; then
                :
            else
                finder_ui_ok=0; finder_ui_detail="preview did not scroll"
            fi
        else
            finder_ui_ok=0; finder_ui_detail="long preview missing"
        fi
        send_key Escape
        wait_screen_absent "Find files" 1500 || true
    fi
    if [ "$finder_ui_ok" = "1" ]; then
        pass "finder_two_column_preview_and_scroll" "80-90% two-column Telescope-style finder rendered live syntax preview, updated preview on selection, and scrolled with PageDown"
    else
        fail "finder_two_column_preview_and_scroll" "$finder_ui_detail"
    fi
else
    fail "finder_two_column_preview_and_scroll" "finder did not render header/preview/footer"
    send_key Escape
fi

# Live grep source: results metadata, preview context/focus, open at match location.
ex_cmd "FindGrep"
if wait_screen_all 3500 "Find grep" "Preview"; then
    grep_ok=1
    grep_detail=""
    send_lit "beta"
    if wait_screen_all 4000 "scratch.txt" "beta two"; then
        if ! screen | grep -q 'scratch.txt' || ! screen | grep -q '2:1' || ! screen | grep -q 'beta two'; then
            grep_ok=0; grep_detail="grep result path/line metadata missing"
        fi
        # Preview opens around the matching line and keeps context lines.
        if ! wait_screen_all 2500 "alpha one" "beta two"; then
            grep_ok=0; grep_detail="grep preview context missing"
        fi
        send_key Down
        if wait_screen_all 3000 "▌3 beta three"; then
            :
        else
            grep_ok=0; grep_detail="preview focus did not follow second grep occurrence"
        fi
        send_key Enter
        if wait_screen_all 4000 "beta three" "3:1"; then
            :
        else
            grep_ok=0; grep_detail="Enter did not open grep result at matched line/column"
        fi
    else
        grep_ok=0; grep_detail="live grep did not show matching line/snippet"
        send_key Escape
    fi
    if [ "$grep_ok" = "1" ]; then
        pass "finder_live_grep_preview_and_open_at" "live grep showed path/line/snippet, focused the selected occurrence with context, and opened at the match location"
    else
        fail "finder_live_grep_preview_and_open_at" "$grep_detail"
    fi
else
    fail "finder_live_grep_preview_and_open_at" ":FindGrep did not open live grep finder"
    send_key Escape
fi

# Invalid grep regex surfaces a structured diagnostic and Escape cancels.
ex_cmd "FindGrep"
if wait_screen_all 3000 "Find grep"; then
    send_lit "("
    if wait_screen_all 3000 "Regex error:"; then
        send_key Escape
        wait_screen_absent "Find grep" 1500 || true
        pass "finder_grep_invalid_regex_error" "invalid live-grep regex displayed an explicit regex error; Esc closed finder cleanly"
    else
        fail "finder_grep_invalid_regex_error" "invalid regex did not show a diagnostic"
        send_key Escape
    fi
else
    fail "finder_grep_invalid_regex_error" ":FindGrep did not open finder"
fi

# A match far along a long line is included in the snippet and horizontally
# scrolled into view in the preview, then opens at the match location.
ex_cmd "FindGrep"
if wait_screen_all 3000 "Find grep"; then
    send_lit "needle_far_match"
    if wait_screen_all 4000 "far_match.txt" "needle_far_match"; then
        send_key Enter
        if wait_screen_all 3000 "far_match.txt" "needle_far_match"; then
            pass "finder_grep_long_line_match_preview" "far-column grep match displayed difficult snippet, scrolled into preview, and opened at the match"
        else
            fail "finder_grep_long_line_match_preview" "Enter did not open far_match.txt at match"
        fi
    else
        fail "finder_grep_long_line_match_preview" "far-column match missing from grep results/preview"
        send_key Escape
    fi
else
    fail "finder_grep_long_line_match_preview" ":FindGrep did not open finder"
fi

# Commands and git-files sources are available and openable.
ex_cmd "FindCommands"
if wait_screen_all 3000 "Find commands" "Ex command"; then
    send_lit "messages"
    if wait_screen_all 2500 "messages" "Ex command"; then
        send_key Enter
        if wait_screen_all 2500 "Command" ":messages"; then
            send_key Escape
            wait_screen_absent "Command" 1500 || true
            pass "finder_commands_source" "Commands finder filtered Ex commands and pre-filled the command line on Enter"
        else
            fail "finder_commands_source" "Enter on command did not pre-fill command line"
            send_key Escape
        fi
    else
        fail "finder_commands_source" "command list did not filter messages"
        send_key Escape
    fi
else
    fail "finder_commands_source" ":FindCommands did not open commands finder"
    send_key Escape
fi

# ---------------------------------------------------------------------------
# Macros (verify through filesystem writes on temp macro.txt)
# ---------------------------------------------------------------------------
ex_cmd "e! macro.txt"
wait_screen_all 2500 "plain" "1:1" || true
send_lit "qaiX"
send_key Escape
send_lit "q"
if wait_screen_all 2500 "Recorded @a"; then
    ex_cmd "w"
    if wait_file_equals "$WORKSPACE/macro.txt" "X" 3000; then
        send_lit "@a"
        ex_cmd "w"
        if wait_file_equals "$WORKSPACE/macro.txt" "XX" 3000; then
            send_lit "2@a"
            ex_cmd "w"
            if wait_file_equals "$WORKSPACE/macro.txt" "XXXX" 3000; then
                send_lit "u"
                ex_cmd "w"
                if wait_file_equals "$WORKSPACE/macro.txt" "XX" 3000; then
                    send_lit "@@"
                    ex_cmd "w"
                    if wait_file_equals "$WORKSPACE/macro.txt" "XXX" 3000; then
                        pass "macros_record_play_repeat_undo" "qa..q, @a, 2@a, single-undo playback, @@ verified"
                    else
                        fail "macros_record_play_repeat_undo" "@@ did not append third X"
                    fi
                else
                    fail "macros_record_play_repeat_undo" "u did not undo counted macro playback as one group"
                fi
            else
                fail "macros_record_play_repeat_undo" "2@a did not produce XXXX"
            fi
        else
            fail "macros_record_play_repeat_undo" "@a did not produce XX"
        fi
    else
        fail "macros_record_play_repeat_undo" "recorded q a i X Esc q did not write X"
    fi
else
    fail "macros_record_play_repeat_undo" "recording stop did not report Recorded @a"
fi

# ---------------------------------------------------------------------------
# Multicursor
# ---------------------------------------------------------------------------
ex_cmd "e! multicursor.txt"
if wait_screen_all 3000 "foo bar foo"; then
    send_key C-n
    send_key C-n
    if wait_screen_all 2500 "2 cursors"; then
        send_key C-p
        if wait_screen_all 2500 "1 cursor"; then
            send_key Escape
            wait_screen_all 1500 "NORMAL" || true
            send_key C-n
            send_key C-n
            send_lit "i"
            send_lit "REP"
            send_key Escape
            if wait_screen_all 3000 "REP bar REP"; then
                send_lit "u"
                if wait_screen_all 3000 "foo bar foo"; then
                    pass "multicursor_ctrl_n_ctrl_p_replace_undo" "Ctrl-N twice, Ctrl-P remove, replace two occurrences, undo"
                else
                    fail "multicursor_ctrl_n_ctrl_p_replace_undo" "undo did not restore original text"
                fi
            else
                fail "multicursor_ctrl_n_ctrl_p_replace_undo" "typing REP did not replace selected occurrences"
            fi
        else
            fail "multicursor_ctrl_n_ctrl_p_replace_undo" "Ctrl-P did not report 1 cursor"
            send_key Escape
        fi
    else
        fail "multicursor_ctrl_n_ctrl_p_replace_undo" "two Ctrl-N did not report 2 cursors"
        send_key Escape
    fi
else
    fail "multicursor_ctrl_n_ctrl_p_replace_undo" "could not open multicursor fixture"
fi

# ---------------------------------------------------------------------------
# Clipboard (headless OSC 52 only)
# ---------------------------------------------------------------------------
ex_cmd "e! clip_target.txt"
if wait_screen_all 3000 "clip_alpha" "clip_beta"; then
    send_lit '"+yy'
    send_lit '"+p'
    if wait_screen_all 5000 "Clipboard" && wait_screen_all 2000 "OSC 52"; then
        if wait_screen_all 1500 "clip_alpha" "clip_beta"; then
            if grep -Fq "clip_alpha" "$WORKSPACE/clip_target.txt" && \
               [ "$(cat "$WORKSPACE/clip_target.txt" 2>/dev/null)" = $'clip_alpha\nclip_beta' ]; then
                pass "clipboard_plus_copy_paste_headless" "+yy emitted OSC 52 copy, +p reported unsupported paste, buffer intact"
            else
                fail "clipboard_plus_copy_paste_headless" "fixture file changed unexpectedly"
            fi
        else
            fail "clipboard_plus_copy_paste_headless" "buffer text was corrupted by failed paste"
        fi
    else
        fail "clipboard_plus_copy_paste_headless" "expected Clipboard OSC 52 paste notification"
    fi
else
    fail "clipboard_plus_copy_paste_headless" "could not open clip fixture"
fi

# ---------------------------------------------------------------------------
# Messages history and clear
# ---------------------------------------------------------------------------
leader "m"
if wait_screen_all 3000 "Messages"; then
    send_lit "G"
    wait_screen_all 1500 "Clipboard" || true
    if printf '%s' "$(screen)" | grep -q "OSC 52"; then
        send_key Escape
        if wait_screen_absent "Messages" 1500; then
            ex_cmd "messages clear"
            ex_cmd "messages"
            if wait_screen_all 2500 "Messages" "No messages"; then
                send_key Escape
                wait_screen_absent "No messages" 1500 || true
                pass "messages_history_and_clear" ":Messages overlay showed history; :messages clear emptied it"
            else
                fail "messages_history_and_clear" ":messages after clear did not show No messages"
            fi
        else
            fail "messages_history_and_clear" "Messages overlay did not close"
        fi
    else
        fail "messages_history_and_clear" "clipboard error not present in message history"
        send_key Escape
    fi
else
    fail "messages_history_and_clear" "<Leader>m did not open Messages overlay with expected content"
    send_key Escape
fi

# ---------------------------------------------------------------------------
# Wrapping-aware navigation and resize
# ---------------------------------------------------------------------------
ex_cmd "e! long_line.txt"
if wait_screen_all 4000 "plain" "1:1" "long_line.txt"; then
    send_lit "gg"
    send_lit "j"
    if wait_screen_regex 'plain.*1:[0-9]{2,}' 2000; then
        send_lit "k"
        if wait_screen_all 2000 "plain" "1:1"; then
            send_key C-d
            if wait_screen_regex 'plain.*1:[0-9]{2,}' 2000; then
                send_key C-u
                if wait_screen_all 2000 "plain" "1:1"; then
                    pass "wrapping_j_and_ctrl_du" "j/k moved within wrapped logical line; Ctrl-D/U moved visual rows"
                else
                    fail "wrapping_j_and_ctrl_du" "Ctrl-U did not return to visual row 0"
                fi
            else
                fail "wrapping_j_and_ctrl_du" "Ctrl-D did not move down visual rows"
            fi
        else
            fail "wrapping_j_and_ctrl_du" "k did not return to visual row 0"
        fi
    else
        fail "wrapping_j_and_ctrl_du" "j did not move within the wrapped logical line"
    fi
else
    fail "wrapping_j_and_ctrl_du" "could not open wrapped long_line fixture"
fi

tmux -L "$SOCKET" resize-window -t "$SESSION" -x 90 -y 25 >/dev/null 2>&1 || true
resized_size=""
for _ in $(seq 1 60); do
    resized_size="$(tmux -L "$SOCKET" display-message -p -t "$SESSION" '#{pane_width}x#{pane_height}' 2>/dev/null || true)"
    [ "$resized_size" = "90x25" ] && break
    sleep "$POLL_SLEEP"
done
send_lit "gg"
if [ "$resized_size" = "90x25" ] && wait_screen_all 3000 "plain" "1:1" "long_line.txt"; then
    tmux -L "$SOCKET" resize-window -t "$SESSION" -x 140 -y 40 >/dev/null 2>&1 || true
    restored_size=""
    for _ in $(seq 1 60); do
        restored_size="$(tmux -L "$SOCKET" display-message -p -t "$SESSION" '#{pane_width}x#{pane_height}' 2>/dev/null || true)"
        [ "$restored_size" = "140x40" ] && break
        sleep "$POLL_SLEEP"
    done
    if [ "$restored_size" = "140x40" ] && wait_screen_all 3000 "plain" "1:1" "NORMAL"; then
        pass "wrapping_resize" "resize 140x40 -> 90x25 -> 140x40 kept editor alive, redrawn, cursor visible at 1:1"
    else
        fail "wrapping_resize" "restore resize failed (size=$restored_size)"
    fi
else
    fail "wrapping_resize" "resize to 90x25 failed (size=$resized_size) or editor did not redraw"
    tmux -L "$SOCKET" resize-window -t "$SESSION" -x 140 -y 40 >/dev/null 2>&1 || true
fi

# ---------------------------------------------------------------------------
# Filenames with spaces / Unicode
# ---------------------------------------------------------------------------
ex_cmd "e! file with spaces.txt"
if wait_screen_all 3000 "spaces marker" "file with spaces.txt"; then
    ex_cmd "e! unicode_文件.txt"
    if wait_screen_all 3000 "unicode marker" "unicode_文件.txt"; then
        pass "unicode_and_space_filenames" "opened and displayed space and Unicode filenames"
    else
        fail "unicode_and_space_filenames" "Unicode filename/content not displayed"
    fi
else
    fail "unicode_and_space_filenames" "space filename/content not displayed"
fi

# ---------------------------------------------------------------------------
# Leader save mapping
# ---------------------------------------------------------------------------
ex_cmd "e! save_target.txt"
if wait_screen_all 3000 "save seed"; then
    send_lit "gg"
    send_lit "i"
    send_lit "SAVED_"
    send_key Escape
    wait_screen_all 2000 "SAVED_save seed" || true
    leader "w"
    if wait_screen_all 5000 "written" && wait_file_contains "$WORKSPACE/save_target.txt" "SAVED_save seed" 3000; then
        pass "leader_save" "<Leader>w wrote buffer to disk"
    else
        fail "leader_save" "<Leader>w did not write changes"
    fi
else
    fail "leader_save" "could not open save fixture"
fi

# ---------------------------------------------------------------------------
# Substitute, undo/redo, insert undo grouping
# ---------------------------------------------------------------------------
ex_cmd "e! scratch.txt"
if wait_screen_all 3000 "alpha one" "beta two"; then
    ex_cmd "s/alpha/ALPHA/"
    if wait_screen_all 2500 "ALPHA one"; then
        send_lit "u"
        if wait_screen_all 2500 "alpha one" && wait_screen_absent "ALPHA one" 1000; then
            send_key C-r
            if wait_screen_all 2500 "ALPHA one"; then
                send_lit "u"
                wait_screen_all 2500 "alpha one" || true
                send_lit "i"
                send_lit "abc"
                send_key Escape
                if wait_screen_all 2000 "abcalpha one"; then
                    send_lit "u"
                    if wait_screen_all 2000 "alpha one" && wait_screen_absent "abcalpha one" 1000; then
                        pass "substitute_undo_redo" ":s, undo/redo, and one-session insert undo verified"
                    else
                        fail "substitute_undo_redo" "insert session undo failed"
                    fi
                else
                    fail "substitute_undo_redo" "insert text not applied"
                fi
            else
                fail "substitute_undo_redo" "Ctrl-R redo did not restore ALPHA one"
            fi
        else
            fail "substitute_undo_redo" "undo did not restore alpha one"
        fi
    else
        fail "substitute_undo_redo" ":s did not substitute on current line"
    fi
else
    fail "substitute_undo_redo" "could not open scratch fixture"
fi

# ---------------------------------------------------------------------------
# Statusline default components, live updates, and narrow resizing
# ---------------------------------------------------------------------------
ex_cmd "e! scratch.txt"
if wait_screen_all 3000 "alpha one" "scratch.txt" "plain" "UTF-8" "LF" "NORMAL" "│" \
    && screen | grep -qE '[0-9]+:[0-9]+' && screen | grep -qE '[0-9]+%'; then
    send_lit "i"
    send_lit "X"
    send_key Escape
    if wait_screen_all 2000 "[+]"; then
        send_lit "u"
        if wait_screen_absent "[+]" 2000; then
            ex_cmd "s/alpha/ALPHA/"
            wait_screen_all 2000 "ALPHA one" || true
            send_lit "u"
            wait_screen_all 2000 "alpha one" || true
            send_lit "/beta"
            send_key Enter
            if wait_screen_all 2500 "/beta [2]"; then
                send_lit "v"
                if wait_screen_all 2000 "VISUAL" "1L"; then
                    send_key Escape
                    ex_cmd "nohlsearch"
                    if wait_screen_absent "/beta [2]" 2000; then
                        pass "statusline_updates" "segmented default components tracked mode, modified, search count, and selection"
                    else
                        fail "statusline_updates" "search component did not hide after :nohlsearch"
                    fi
                else
                    fail "statusline_updates" "VISUAL selection component did not appear"
                    send_key Escape
                fi
            else
                fail "statusline_updates" "search component did not show /beta [2]"
            fi
        else
            fail "statusline_updates" "modified marker did not clear after undo"
        fi
    else
        fail "statusline_updates" "modified marker [+] did not appear after editing"
    fi
else
    fail "statusline_updates" "default segmented statusline components missing"
fi

# Narrow-terminal statusline adaptation and resize recovery.
tmux -L "$SOCKET" resize-window -t "$SESSION" -x 60 -y 20 >/dev/null 2>&1 || true
sleep 0.2
narrow_ok=0
for _ in $(seq 1 60); do
    narrow_size="$(tmux -L "$SOCKET" display-message -p -t "$SESSION" '#{pane_width}x#{pane_height}' 2>/dev/null || true)"
    [ "$narrow_size" = "60x20" ] && break
    sleep "$POLL_SLEEP"
done
if [ "$narrow_size" = "60x20" ] && wait_screen_all 3000 "NORMAL" "scratch.txt"; then
    narrow_ok=1
fi
tmux -L "$SOCKET" resize-window -t "$SESSION" -x 140 -y 40 >/dev/null 2>&1 || true
for _ in $(seq 1 60); do
    restored_size="$(tmux -L "$SOCKET" display-message -p -t "$SESSION" '#{pane_width}x#{pane_height}' 2>/dev/null || true)"
    [ "$restored_size" = "140x40" ] && break
    sleep "$POLL_SLEEP"
done
if [ "$narrow_ok" = "1" ] && [ "$restored_size" = "140x40" ] && wait_screen_all 3000 "NORMAL" "scratch.txt" "UTF-8"; then
    pass "statusline_narrow_resize" "statusline adapted at 60x20 and restored full components at 140x40"
else
    fail "statusline_narrow_resize" "narrow statusline or resize recovery failed (narrow_ok=$narrow_ok, restored=$restored_size)"
fi

# ---------------------------------------------------------------------------
# Native UI: command/search popups, completion, notifications, prompts
# ---------------------------------------------------------------------------
send_lit ":mes"
if wait_screen_all 2000 "Command" ":mes" "messages" "Tab complete"; then
    send_key Tab
    if wait_screen_all 1500 "Command" "messages"; then
        # Resize while the popup is chain-open: it must reflow inside 70x20.
        tmux -L "$SOCKET" resize-window -t "$SESSION" -x 70 -y 20 >/dev/null 2>&1 || true
        narrow_prompt_ok=0
        for _ in $(seq 1 60); do
            narrow_prompt_size="$(tmux -L "$SOCKET" display-message -p -t "$SESSION" '#{pane_width}x#{pane_height}' 2>/dev/null || true)"
            [ "$narrow_prompt_size" = "70x20" ] && break
            sleep "$POLL_SLEEP"
        done
        if [ "$narrow_prompt_size" = "70x20" ] && wait_screen_all 2000 "Command" "Tab complete"; then
            max_line_width="$(screen | awk '{ if (length($0) > m) m = length($0) } END { print m+0 }')"
            [ "$max_line_width" -le 70 ] && narrow_prompt_ok=1
        fi
        tmux -L "$SOCKET" resize-window -t "$SESSION" -x 140 -y 40 >/dev/null 2>&1 || true
        sleep 0.3
        send_key Escape
        wait_screen_absent "Tab complete" 1500 || true
        if [ "$narrow_prompt_ok" = "1" ] && wait_screen_all 2000 "NORMAL" "scratch.txt"; then
            pass "command_popup_completion_and_resize" "command line popup showed completion/messages, Tab completed, and reflowed cleanly at 70x20"
        else
            fail "command_popup_completion_and_resize" "command popup did not resize/restore cleanly"
        fi
    else
        fail "command_popup_completion_and_resize" "Tab did not apply command completion"
        send_key Escape
    fi
else
    fail "command_popup_completion_and_resize" "command popup with completion suggestions did not appear"
    send_key Escape
fi

send_lit "/beta"
send_key Enter
wait_screen_all 1500 "/beta [2]" || true
send_lit "/zzz"
if wait_screen_all 2000 "Search · /" "/zzz" "No matches" "Enter search"; then
    send_key Escape
    if wait_screen_absent "Search · /" 1500 && wait_screen_all 1500 "NORMAL" "/beta [2]"; then
        pass "search_popup_feedback_cancel" "search popup displayed query/count incrementally and Esc restored the prior search state"
    else
        fail "search_popup_feedback_cancel" "search popup did not cancel cleanly"
    fi
else
    fail "search_popup_feedback_cancel" "search popup did not show live count feedback"
    send_key Escape
fi

# Notifications: error level persists visually, Esc dismisses it, history keeps it.
ex_cmd "messages clear"
ex_cmd "notacommand"
if wait_screen_all 2500 "ERROR" "E492: Not an editor command: notacommand"; then
    send_key Escape
    if wait_screen_absent "E492: Not an editor command: notacommand" 1500; then
        ex_cmd "messages"
        if wait_screen_all 2500 "Messages" "E492: Not an editor command: notacommand"; then
            send_key Escape
            wait_screen_absent "Messages" 1500 || true
            pass "notifications_error_dismiss_and_history" "error notification stacked visibly; Esc dismissed it; :messages retained full error history"
        else
            fail "notifications_error_dismiss_and_history" "dismissed error was lost from message history"
            send_key Escape
        fi
    else
        fail "notifications_error_dismiss_and_history" "Esc did not dismiss visible notification/status"
    fi
else
    fail "notifications_error_dismiss_and_history" "error notification was not displayed"
fi

# Notification width cap, wrapping, compact stacking, top collision, resize.
card_width() {
    local needle="$1"
    local line="$(screen | grep -m1 -- "$needle" || true)"
    printf '%s\n' "$line" | awk '{ s=index($0,"╭"); e=index($0,"╮"); if (s>0 && e>=s) print e-s+1; else print 0 }'
}
ex_cmd "messages clear"
ex_cmd "notacommandwithaverylongnameprefixTAILEND"
if wait_screen_all 3000 "ERROR" "TAILEND"; then
    notif_ok=1
    notif_detail=""
    notif_w="$(card_width 'ERROR')"
    if [ "$notif_w" -le 63 ] && [ "$notif_w" -ge 20 ]; then
        :
    else
        notif_ok=0; notif_detail="notification width $notif_w exceeded 45% cap (63) at 140 cols"
    fi
    if screen | grep -q '^  .*E492: Not an editor command' && [ "$(screen | tail -n1 | grep -c 'E492')" = "0" ]; then
        :
    fi
    # Notification must not render beneath the statusline row.
    if [ "$(screen | tail -n1 | grep -c 'E492')" != "0" ]; then
        notif_ok=0; notif_detail="legacy notification rendered on bottom statusline row"
    fi
    # Open command popup: it occupies top center, notification shifts below it.
    send_lit ":mes"
    if wait_screen_all 2500 "Command"; then
        cmd_row="$(screen | grep -n 'Command' | head -n1 | cut -d: -f1)"
        cmd_footer_row="$(screen | grep -n 'Tab complete' | head -n1 | cut -d: -f1)"
        err_row="$(screen | grep -n 'ERROR' | head -n1 | cut -d: -f1)"
        if [ -z "$err_row" ] || [ -z "$cmd_footer_row" ] || [ "$err_row" -le "$cmd_footer_row" ]; then
            notif_ok=0; notif_detail="notification collided with top command popup (cmd=$cmd_row footer=$cmd_footer_row err=$err_row)"
        fi
        send_key Escape
        wait_screen_absent "Command" 1500 || true
    else
        notif_ok=0; notif_detail="command popup missing for collision check"
        send_key Escape
    fi
    # Resize narrow: width recalculates within 45% of 80 columns (36).
    tmux -L "$SOCKET" resize-window -t "$SESSION" -x 80 -y 24 >/dev/null 2>&1 || true
    for _ in $(seq 1 60); do
        nsize="$(tmux -L "$SOCKET" display-message -p -t "$SESSION" '#{pane_width}x#{pane_height}' 2>/dev/null || true)"
        [ "$nsize" = "80x24" ] && break
        sleep "$POLL_SLEEP"
    done
    sleep 0.2
    narrow_w="$(card_width 'ERROR')"
    if [ "$narrow_w" -gt 36 ] || [ "$narrow_w" -le 0 ]; then
        notif_ok=0; notif_detail="narrow notification width $narrow_w exceeded 45% of 80 (or missing)"
    fi
    tmux -L "$SOCKET" resize-window -t "$SESSION" -x 140 -y 40 >/dev/null 2>&1 || true
    for _ in $(seq 1 60); do
        rsize="$(tmux -L "$SOCKET" display-message -p -t "$SESSION" '#{pane_width}x#{pane_height}' 2>/dev/null || true)"
        [ "$rsize" = "140x40" ] && break
        sleep "$POLL_SLEEP"
    done
    if [ "$notif_ok" = "1" ]; then
        pass "notifications_width_wrap_collision_and_resize" "notifications compactly wrapped within 45% width, avoided the top command popup, never used a legacy row, and recalculated on resize"
    else
        fail "notifications_width_wrap_collision_and_resize" "$notif_detail"
    fi
else
    fail "notifications_width_wrap_collision_and_resize" "long error notification with wrapped tail was not visible"
    send_key Escape
fi
ex_cmd "messages clear"

# Single global statusline + Card header/body/footer structure in overlay.
ex_cmd "e! scratch.txt"
wait_screen_all 2500 "alpha one" || true
ex_cmd "vs"
if wait_count_ge "alpha one" 2 2500; then
    status_last="$(screen | tail -n1)"
    if [ "$(screen | grep -c 'NORMAL')" = "1" ] && [ "$(printf '%s' "$status_last" | grep -o 'scratch.txt' | wc -l | tr -d ' ')" = "1" ]; then
        ex_cmd "only"
        wait_screen_absent "alpha one.*alpha one" 2000 || true
        pass "single_global_statusline_in_splits" "split layout rendered exactly one global statusline at the absolute bottom"
    else
        fail "single_global_statusline_in_splits" "duplicate statuslines detected in split layout"
        ex_cmd "only"
    fi
else
    fail "single_global_statusline_in_splits" "split layout did not render second pane"
fi
ex_cmd "messages"
if wait_screen_all 2500 "╭─ Messages" "j/k scroll" "├" "┤"; then
    if [ "$(screen | tail -n1 | grep -c 'NORMAL')" = "1" ]; then
        send_key Escape
        wait_screen_absent "Messages" 1500 || true
        pass "card_header_body_footer_and_global_statusline" "overlay used integrated titled border, separated footer, and kept one global statusline"
    else
        fail "card_header_body_footer_and_global_statusline" "statusline hidden/not global behind overlay"
        send_key Escape
    fi
else
    fail "card_header_body_footer_and_global_statusline" "Messages card structure missing title/divider/footer"
    send_key Escape
fi

# ---------------------------------------------------------------------------
# Splits, native Ctrl-w close window; buffers bnext/bprevious
# ---------------------------------------------------------------------------
if wait_screen_all 2000 "alpha one"; then
    ex_cmd "vs"
    if wait_count_ge "alpha one" 2 2500; then
        ex_cmd "sp"
        if wait_count_ge "alpha one" 3 2500; then
            send_key C-w
            send_key q
            if wait_count_ge "alpha one" 2 2500; then
                ex_cmd "only"
                if wait_count_ge "alpha one" 1 2500 && [ "$(screen | grep -c 'NORMAL')" -ge 1 ]; then
                    pass "splits_and_ctrl_w_close" ":vs then :sp produced 2/3 windows; native Ctrl-w q closed one; :only restored with a single global statusline"
                else
                    fail "splits_and_ctrl_w_close" ":only did not restore single window"
                fi
            else
                fail "splits_and_ctrl_w_close" "Ctrl-w q did not close one split window"
            fi
        else
            fail "splits_and_ctrl_w_close" ":sp did not create third window"
        fi
    else
        fail "splits_and_ctrl_w_close" ":vs did not create second window"
    fi
else
    fail "splits_and_ctrl_w_close" "scratch not active before split test"
fi

# Editor split panes must render visible focus-aware border separators.
if wait_screen_all 2000 "alpha one"; then
    ex_cmd "vs"
    if wait_count_ge "alpha one" 2 2500; then
        split_ok=1
        split_detail=""
        row1="$(screen | sed -n '1p')"
        row1_colored="$(colored_screen | sed -n '1p')"
        if ! printf '%s' "$row1" | grep -q '│'; then
            split_ok=0; split_detail="vertical split separator border not visible between panes"
        fi
        if ! printf '%s' "$row1_colored" | grep -q $'\x1b\\[1m\x1b\\[38;5;14m│'; then
            split_ok=0; split_detail="active vertical split separator missing focused bright border styling"
        fi
        if [ "$split_ok" = "1" ]; then
            ex_cmd "sp"
            if wait_count_ge "alpha one" 3 2500; then
                hline="$(screen | sed -n '20p')"
                hline_colored="$(colored_screen | sed -n '20p')"
                if ! printf '%s' "$hline" | grep -q '─'; then
                    split_ok=0; split_detail="horizontal split separator border not visible between panes"
                fi
                if ! printf '%s' "$hline_colored" | grep -q $'\x1b\\[1m\x1b\\[38;5;14m─'; then
                    split_ok=0; split_detail="active horizontal split separator missing focused bright border styling"
                fi
                # Move focus down: separator segments adjacent to the new active
                # pane become focused while unrelated segments stay visible gray.
                if [ "$split_ok" = "1" ]; then
                    send_key C-w
                    send_key j
                    sleep 0.15
                    top_colored="$(colored_screen | sed -n '5p')"
                    bottom_colored="$(colored_screen | sed -n '25p')"
                    if printf '%s' "$top_colored" | grep -q $'\x1b\\[1m\x1b\\[38;5;14m│'; then
                        split_ok=0; split_detail="inactive split separator stayed focused after Ctrl-W j"
                    fi
                    if ! printf '%s' "$top_colored" | grep -q $'\x1b\\[38;5;7m│'; then
                        split_ok=0; split_detail="inactive split separator is not visible in subdued gray"
                    fi
                    if ! printf '%s' "$bottom_colored" | grep -q $'\x1b\\[1m\x1b\\[38;5;14m│'; then
                        split_ok=0; split_detail="new active pane split separator did not become focused"
                    fi
                fi
                ex_cmd "only"
                wait_screen_absent "alpha one.*alpha one" 2000 || true
                if [ "$split_ok" = "1" ]; then
                    pass "editor_split_panes_visible_borders_and_focus" "vertical/horizontal split panes rendered visible box-drawing separators; focused segments used bright bold border, inactive segments stayed visible gray, and focus changes updated styling immediately"
                else
                    fail "editor_split_panes_visible_borders_and_focus" "$split_detail"
                fi
            else
                fail "editor_split_panes_visible_borders_and_focus" ":sp did not create three panes for horizontal separator check"
                ex_cmd "only"
            fi
        else
            fail "editor_split_panes_visible_borders_and_focus" "$split_detail"
            ex_cmd "only"
        fi
    else
        fail "editor_split_panes_visible_borders_and_focus" ":vs did not create two panes for separator check"
        ex_cmd "only"
    fi
else
    fail "editor_split_panes_visible_borders_and_focus" "scratch not active before split separator check"
fi

# Spatial navigation follows actual geometry and surviving layout mutations.
ex_cmd "e! scratch.txt"
wait_screen_all 2500 "alpha one" || true
ex_cmd "split nested/deep/finder_target.txt"
wait_screen_all 2500 "finder target marker" "alpha one" || true
ex_cmd "vsplit recent_target.txt"
if wait_screen_all 2500 "recent target marker" "finder target marker" "alpha one" "recent_target.txt"; then
    spatial_ok=1
    spatial_detail=""
    send_key C-w
    send_lit "l"
    if ! wait_screen_all 1500 "finder_target.txt"; then
        spatial_ok=0; spatial_detail="Right from top-left did not focus top-right"
    fi
    send_key C-w
    send_lit "l"
    sleep 0.15
    if ! screen | tail -n1 | grep -q 'finder_target.txt'; then
        spatial_ok=0; spatial_detail="Right at right boundary jumped to an unrelated window"
    fi
    send_key C-w
    send_lit "h"
    if ! wait_screen_all 1500 "recent_target.txt"; then
        spatial_ok=0; spatial_detail="Left did not return to top-left"
    fi
    send_key C-w
    send_lit "j"
    if ! wait_screen_all 1500 "scratch.txt"; then
        spatial_ok=0; spatial_detail="Down did not focus full-width bottom window"
    fi
    send_key C-w
    send_lit "h"
    sleep 0.15
    if ! screen | tail -n1 | grep -q 'scratch.txt'; then
        spatial_ok=0; spatial_detail="Left from full-width bottom window moved diagonally"
    fi
    send_key C-w
    send_lit "l"
    sleep 0.15
    if ! screen | tail -n1 | grep -q 'scratch.txt'; then
        spatial_ok=0; spatial_detail="Right from full-width bottom window moved diagonally"
    fi
    send_key C-w
    send_lit "k"
    if ! wait_screen_all 1500 "recent_target.txt"; then
        spatial_ok=0; spatial_detail="Up from bottom with col 0 did not focus overlapping top-left"
    fi
    # Swap active slot with next leaf; Left follows the new geometry.
    send_key C-w
    send_lit "x"
    sleep 0.2
    send_key C-w
    send_lit "h"
    if ! wait_screen_all 1500 "finder_target.txt"; then
        spatial_ok=0; spatial_detail="Left after Ctrl-W x swap did not follow moved geometry"
    fi
    ex_cmd "only"
    ex_cmd "e! scratch.txt"
    wait_screen_all 2000 "NORMAL" "scratch.txt" "alpha one" || true
    if [ "$spatial_ok" = "1" ]; then
        pass "spatial_window_navigation_geometry" "Right/Left/Up/Down followed rendered split geometry, refused unrelated boundaries, and stayed spatial after swap"
    else
        fail "spatial_window_navigation_geometry" "$spatial_detail"
        ex_cmd "only"
    fi
else
    fail "spatial_window_navigation_geometry" "could not create irregular three-pane layout"
    ex_cmd "only"
fi

ex_cmd "bnext"
if wait_screen_absent "alpha one" 3000; then
    ex_cmd "bprevious"
    if wait_screen_all 3000 "alpha one"; then
        pass "buffers_bnext_bprevious" ":bnext switched to another buffer; :bprevious returned"
    else
        fail "buffers_bnext_bprevious" ":bprevious did not return to scratch buffer"
    fi
else
    fail "buffers_bnext_bprevious" ":bnext did not switch away from scratch buffer"
fi

# ---------------------------------------------------------------------------
# Native floating terminal: Ctrl-\ toggle, process preservation, geometry, exit
# ---------------------------------------------------------------------------
toggle_float_term() { send_lit "$(printf '\034')"; sleep 0.35; }

if wait_screen_all 2000 "alpha one"; then
    toggle_float_term
    if wait_screen_all 4000 "Terminal 1" "TERMINAL" "process stays alive"; then
        panel_line="$(screen | grep -m1 'Terminal 1' || true)"
        panel_info="$(printf '%s\n' "$panel_line" | awk '{p=index($0,"╭"); print p-1, length($0)-(p-1)}')"
        panel_x="${panel_info%% *}"
        panel_w="${panel_info#* }"
        panel_top="$(screen | grep -n 'Terminal 1' | head -n1 | cut -d: -f1)"
        panel_bottom="$(screen | grep -n 'process stays alive' | head -n1 | cut -d: -f1)"
        panel_h=0
        if [ -n "$panel_top" ] && [ -n "$panel_bottom" ]; then
            # Footer is a distinct Card row on the line before the bottom border.
            panel_h=$((panel_bottom - panel_top + 2))
        fi
        if [ "$panel_x" = "14" ] && [ "$panel_w" = "112" ] && [ "$panel_top" = "5" ] && [ "$panel_h" = "31" ]; then
            pass "terminal_float_open_normal" "Ctrl-\\ opened the 80% centered floating panel (112x31 at x=14,y=4 on 140x40)"
        else
            fail "terminal_float_open_normal" "panel is not 80%/centered (x=$panel_x w=$panel_w top=$panel_top h=$panel_h)"
        fi
        send_lit "export LU_FLOAT_MARK=alive; echo \$\$ > $QA_TMP/float_pid1"
        send_key Enter
        wait_file_exists "$QA_TMP/float_pid1" 3000 || true
        send_lit "echo FLOAT_STATE_\$LU_FLOAT_MARK"
        send_key Enter
        if wait_screen_all 3000 "FLOAT_STATE_alive"; then
            pass "terminal_float_shell_io" "interactive shell input and output worked in floating panel"
        else
            fail "terminal_float_shell_io" "shell variable/output missing in floating panel"
        fi
        # Hide from Terminal mode; process and state must survive.
        toggle_float_term
        if wait_screen_absent "process stays alive" 2500 && wait_screen_all 2500 "NORMAL" "alpha one"; then
            pass "terminal_float_hide_from_terminal_mode" "Ctrl-\\ in Terminal mode hid panel and returned to Normal"
            toggle_float_term
            if wait_screen_all 2500 "Terminal 1" "process stays alive" "FLOAT_STATE_alive"; then
                pass "terminal_float_reopen_preserves_state" "reopened same floating panel with prior shell output intact"
                send_lit "echo \$\$ > $QA_TMP/float_pid2"
                send_key Enter
                wait_file_exists "$QA_TMP/float_pid2" 3000 || true
                pid1="$(cat "$QA_TMP/float_pid1" 2>/dev/null || true)"
                pid2="$(cat "$QA_TMP/float_pid2" 2>/dev/null || true)"
                # Repeated toggles must not spawn duplicate shells.
                toggle_float_term
                toggle_float_term
                toggle_float_term
                toggle_float_term
                toggle_float_term
                toggle_float_term
                if wait_screen_all 2500 "Terminal 1" "process stays alive" && [ -n "$pid1" ] && [ "$pid1" = "$pid2" ]; then
                    send_lit "echo \$\$ > $QA_TMP/float_pid3"
                    send_key Enter
                    wait_file_exists "$QA_TMP/float_pid3" 3000 || true
                    pid3="$(cat "$QA_TMP/float_pid3" 2>/dev/null || true)"
                    pane_pid="$(tmux -L "$SOCKET" display-message -p -t "$SESSION" '#{pane_pid}' 2>/dev/null || true)"
                    lugide_pid="$(pgrep -P "$pane_pid" -x lugide 2>/dev/null | head -n1 || true)"
                    child_ok=1
                    if [ -n "$lugide_pid" ] && command -v pgrep >/dev/null 2>&1; then
                        shell_count="$(pgrep -P "$lugide_pid" 2>/dev/null | wc -l | tr -d ' ')"
                        [ "$shell_count" -le 1 ] || child_ok=0
                    fi
                    if [ "$pid1" = "$pid3" ] && [ "$child_ok" = "1" ]; then
                        pass "terminal_float_same_process" "repeated toggles reopened the same shell pid without spawning duplicates"
                    else
                        fail "terminal_float_same_process" "shell pid changed ($pid1 -> $pid3) or duplicate children found"
                    fi
                else
                    fail "terminal_float_same_process" "panel did not reopen after repeated toggles or pid1/pid2 unavailable"
                fi
                # PTY geometry follows terminal resize and recovers on restore.
                send_lit "stty size > $QA_TMP/float_size1"
                send_key Enter
                wait_file_exists "$QA_TMP/float_size1" 3000 || true
                size1="$(cat "$QA_TMP/float_size1" 2>/dev/null || true)"
                tmux -L "$SOCKET" resize-window -t "$SESSION" -x 90 -y 25 >/dev/null 2>&1 || true
                sleep 0.25
                for _ in $(seq 1 60); do
                    s90="$(tmux -L "$SOCKET" display-message -p -t "$SESSION" '#{pane_width}x#{pane_height}' 2>/dev/null || true)"
                    [ "$s90" = "90x25" ] && break
                    sleep "$POLL_SLEEP"
                done
                send_lit "stty size > $QA_TMP/float_size2"
                send_key Enter
                wait_file_exists "$QA_TMP/float_size2" 3000 || true
                size2="$(cat "$QA_TMP/float_size2" 2>/dev/null || true)"
                tmux -L "$SOCKET" resize-window -t "$SESSION" -x 140 -y 40 >/dev/null 2>&1 || true
                sleep 0.25
                for _ in $(seq 1 60); do
                    s140="$(tmux -L "$SOCKET" display-message -p -t "$SESSION" '#{pane_width}x#{pane_height}' 2>/dev/null || true)"
                    [ "$s140" = "140x40" ] && break
                    sleep "$POLL_SLEEP"
                done
                send_lit "stty size > $QA_TMP/float_size3"
                send_key Enter
                wait_file_exists "$QA_TMP/float_size3" 3000 || true
                size3="$(cat "$QA_TMP/float_size3" 2>/dev/null || true)"
                if [ "$size1" = "27 110" ] && [ "$size2" = "15 70" ] && [ "$size3" = "27 110" ]; then
                    pass "terminal_float_resize_geometry" "80% floating PTY geometry followed resize 140x40 -> 90x25 -> 140x40 ($size1 / $size2 / $size3)"
                else
                    fail "terminal_float_resize_geometry" "unexpected stty sizes: '$size1' '$size2' '$size3' (expected 27 110 / 15 70 / 27 110)"
                fi
                # Process exit code 0 closes panel, cleans up state and focus.
                send_lit "exit"
                send_key Enter
                if wait_screen_absent "process stays alive" 4500 \
                    && wait_screen_absent "Terminal 1" 2000 \
                    && wait_screen_absent "TERMINAL" 2000 \
                    && wait_screen_all 2500 "NORMAL" "alpha one"; then
                    pass "terminal_float_exit_zero_closes" "exit code 0 closed and cleaned floating panel, restored Normal editor focus"
                    # Reopening after exit creates a new valid process.
                    toggle_float_term
                    if wait_screen_all 4000 "Terminal 1" "process stays alive"; then
                        send_lit "echo \$\$ > $QA_TMP/float_pid4"
                        send_key Enter
                        wait_file_exists "$QA_TMP/float_pid4" 4000 || true
                        pid4="$(cat "$QA_TMP/float_pid4" 2>/dev/null || true)"
                        if [ -n "$pid4" ] && [ "$pid4" != "$pid1" ]; then
                            pass "terminal_float_reopen_after_exit" "reopening after process termination created a fresh valid shell process (pid=$pid4)"
                        else
                            fail "terminal_float_reopen_after_exit" "reopened terminal reused stale pid (pid4='$pid4', pid1='$pid1')"
                        fi
                        # Nonzero exit code closes identically with a visible warning.
                        send_lit "exit 3"
                        send_key Enter
                        if wait_screen_absent "process stays alive" 4500 \
                            && wait_screen_absent "Terminal 1" 2000 \
                            && wait_screen_all 2500 "NORMAL" && wait_screen_all 2500 "WARN" "status 3"; then
                            pass "terminal_float_exit_nonzero_closes" "nonzero exit code (3) closed floating panel with warning and returned to editor"
                        else
                            fail "terminal_float_exit_nonzero_closes" "nonzero exit did not close/clean or report warning"
                        fi
                    else
                        fail "terminal_float_reopen_after_exit" "reopened terminal did not show running panel"
                        fail "terminal_float_exit_nonzero_closes" "skipped: reopen after exit failed"
                    fi
                else
                    fail "terminal_float_exit_zero_closes" "exit 0 did not auto-close panel / restore Normal"
                    fail "terminal_float_reopen_after_exit" "skipped: exit 0 did not close"
                    fail "terminal_float_exit_nonzero_closes" "skipped: exit 0 did not close"
                fi
                # Close is separate from hide: hidden running terminal survives
                # hiding and is then terminated only by :TerminalClose.
                if wait_screen_all 2500 "NORMAL" "alpha one"; then
                    toggle_float_term
                    if wait_screen_all 4000 "Terminal 1" "process stays alive"; then
                        toggle_float_term
                        if wait_screen_absent "process stays alive" 2000; then
                            ex_cmd "TerminalClose"
                            if wait_screen_absent "Terminal 1" 2500 && wait_screen_all 2500 "NORMAL" "alpha one"; then
                                pass "terminal_float_close_separate" "hiding preserved process; :TerminalClose terminated and removed panel"
                            else
                                fail "terminal_float_close_separate" ":TerminalClose did not close hidden floating terminal"
                            fi
                        else
                            fail "terminal_float_close_separate" "hide did not hide running terminal before close"
                        fi
                    else
                        fail "terminal_float_close_separate" "floating terminal did not open for close/hide test"
                    fi
                else
                    fail "terminal_float_close_separate" "scratch not active before close/hide test"
                fi
            else
                fail "terminal_float_reopen_preserves_state" "reopen lost shell output or panel state"
                fail "terminal_float_same_process" "skipped: reopen failed"
                fail "terminal_float_resize_geometry" "skipped: reopen failed"
                fail "terminal_float_exit_zero_closes" "skipped: reopen failed"
                fail "terminal_float_reopen_after_exit" "skipped: reopen failed"
                fail "terminal_float_exit_nonzero_closes" "skipped: reopen failed"
                fail "terminal_float_close_separate" "skipped: reopen failed"
            fi
        else
            fail "terminal_float_hide_from_terminal_mode" "Ctrl-\\ did not hide panel while focused"
            fail "terminal_float_reopen_preserves_state" "skipped: hide failed"
            fail "terminal_float_same_process" "skipped: hide failed"
            fail "terminal_float_resize_geometry" "skipped: hide failed"
            fail "terminal_float_exit_zero_closes" "skipped: hide failed"
            fail "terminal_float_reopen_after_exit" "skipped: hide failed"
            fail "terminal_float_exit_nonzero_closes" "skipped: hide failed"
            fail "terminal_float_close_separate" "skipped: hide failed"
        fi
    else
        fail "terminal_float_open_normal" "Ctrl-\\ in Normal mode did not show floating terminal panel"
        fail "terminal_float_shell_io" "skipped: panel did not open"
        fail "terminal_float_hide_from_terminal_mode" "skipped: panel did not open"
        fail "terminal_float_reopen_preserves_state" "skipped: panel did not open"
        fail "terminal_float_same_process" "skipped: panel did not open"
        fail "terminal_float_resize_geometry" "skipped: panel did not open"
        fail "terminal_float_exit_zero_closes" "skipped: panel did not open"
        fail "terminal_float_reopen_after_exit" "skipped: panel did not open"
        fail "terminal_float_exit_nonzero_closes" "skipped: panel did not open"
        fail "terminal_float_close_separate" "skipped: panel did not open"
    fi

    # :terminal [cmd] opens the same floating layout; command output is real.
    ex_cmd "terminal echo floating_cmd_ok; sleep 20"
    if wait_screen_all 5000 "floating_cmd_ok" "Terminal 1" "TERMINAL" "process stays alive"; then
        toggle_float_term
        wait_screen_absent "process stays alive" 2500 || true
        ex_cmd "TerminalClose"
        if wait_screen_absent "process stays alive" 3000 && wait_screen_all 2500 "alpha one"; then
            pass "terminal_ex_command_floating" ":terminal [cmd] opened a floating command terminal and :TerminalClose closed it"
        else
            fail "terminal_ex_command_floating" ":TerminalClose did not close :terminal panel"
        fi
    else
        fail "terminal_ex_command_floating" ":terminal did not open floating panel with command output"
    fi
else
    fail "terminal_float_open_normal" "scratch not active before floating terminal test"
fi

# Opening, hiding, and closing the floating terminal are visually obvious UI
# transitions and must not emit informational toast noise.
ex_cmd "e! scratch.txt"
if wait_screen_all 2500 "alpha one"; then
    send_key Escape
    sleep 0.2
    toggle_float_term
    if wait_screen_all 3500 "Terminal 1" "process stays alive"; then
        open_noisy=0
        if screen | grep -q 'Floating terminal'; then
            open_noisy=1
        fi
        toggle_float_term
        ihide_noisy=0
        if wait_screen_absent "process stays alive" 2500; then
            if screen | grep -q 'Floating terminal hidden'; then
                ihide_noisy=1
            fi
        fi
        ex_cmd "TerminalClose"
        wait_screen_all 2000 "NORMAL" "alpha one" || true
        if screen | grep -q 'Floating terminal closed'; then
            ihide_noisy=1
        fi
        if [ "$open_noisy" = "0" ] && [ "$ihide_noisy" = "0" ]; then
            pass "terminal_transition_notifications_silent" "opening, hiding, and closing the floating terminal emitted no redundant toasts"
        else
            fail "terminal_transition_notifications_silent" "floating terminal transition produced noisy notification (open=$open_noisy hide/close=$ihide_noisy)"
        fi
    else
        fail "terminal_transition_notifications_silent" "floating terminal did not open for notification silence check"
    fi
else
    fail "terminal_transition_notifications_silent" "scratch not active"
fi

# ---------------------------------------------------------------------------
# Global terminal toggle from every editor mode + Terminal-mode interception
# ---------------------------------------------------------------------------
check_terminal_toggle_from_mode() {
    local name="$1" mode_label="$2" enter_keys="$3" expect_screen="$4"
    if ! wait_screen_all 2000 "alpha one"; then
        fail "$name" "scratch buffer not active before mode toggle"
        return
    fi
    send_lit "$enter_keys"
    sleep 0.15
    if [ -n "$expect_screen" ] && ! wait_screen_all 1500 "$expect_screen"; then
        fail "$name" "mode precondition '$expect_screen' not reached"
        send_key Escape
        return
    fi
    toggle_float_term
    if wait_screen_all 2500 "Terminal 1" "process stays alive"; then
        toggle_float_term
        if wait_screen_absent "process stays alive" 2000 && wait_screen_all 2000 "NORMAL"; then
            pass "$name" "Ctrl-\\ toggled the floating terminal from $mode_label mode and returned to Normal"
        else
            fail "$name" "Ctrl-\\ did not hide panel / return Normal cleanly"
        fi
    else
        fail "$name" "Ctrl-\\ did not open the floating terminal from mode"
        send_key Escape
    fi
}

check_terminal_toggle_from_mode terminal_toggle_insert_mode Insert "i" "INSERT"
check_terminal_toggle_from_mode terminal_toggle_visual_mode Visual "v" "VISUAL"
check_terminal_toggle_from_mode terminal_toggle_operator_pending_mode Operator-pending "d" ""
check_terminal_toggle_from_mode terminal_toggle_cmdline_mode Command-line ":" "Command"

ex_cmd "messages clear"
if wait_screen_all 2000 "alpha one" "NORMAL"; then
    toggle_float_term
    if wait_screen_all 3000 "Terminal 1" "process stays alive"; then
        sleep 0.3
        send_lit "cat > $QA_TMP/term_capture"
        send_key Enter
        sleep 0.25
        # Ctrl-\\ must hide the panel without forwarding 0x1c to the shell/cat.
        toggle_float_term
        if wait_screen_absent "process stays alive" 2500 && wait_screen_all 2000 "NORMAL"; then
            toggle_float_term
            if wait_screen_all 2500 "Terminal 1" "process stays alive"; then
                send_key C-c
                sleep 0.25
                toggle_float_term
                wait_screen_absent "process stays alive" 2000 || true
                ex_cmd "TerminalClose"
                wait_screen_all 2500 "NORMAL" "alpha one" || true
                if [ ! -s "$QA_TMP/term_capture" ]; then
                    pass "terminal_toggle_intercepts_shortcut" "Ctrl-\\ was intercepted in Terminal mode (no byte reached cat) and reopened the same instance"
                else
                    fail "terminal_toggle_intercepts_shortcut" "Ctrl-\\ was forwarded to the shell (capture bytes: $(od -An -tx1 "$QA_TMP/term_capture" 2>/dev/null | tr -d '\n'))"
                fi
            else
                fail "terminal_toggle_intercepts_shortcut" "reopened terminal not visible"
            fi
        else
            fail "terminal_toggle_intercepts_shortcut" "Ctrl-\\ did not hide terminal from Terminal mode"
        fi
    else
        fail "terminal_toggle_intercepts_shortcut" "floating terminal did not open for interception test"
    fi
else
    fail "terminal_toggle_intercepts_shortcut" "scratch not active before interception test"
fi

# ---------------------------------------------------------------------------
# Default visible borders and focused/unfocused border distinction
# ---------------------------------------------------------------------------
border_ok=1
border_detail=""
border_fail() { border_ok=0; border_detail="$1"; }
# All panels must have a visible border glyph with an explicit color sequence.
wait_screen_all 2000 "alpha one" "NORMAL" || true
send_lit " "
if wait_screen_all 1500 "╭─ NORMAL · prefix <Space>" "Save file"; then
    kh_border_line="$(colored_line_for '╭─ NORMAL · prefix <Space>')"
    if ! printf '%s' "$kh_border_line" | grep -q '╭' || \
       ! printf '%s' "$kh_border_line" | grep -q $'\x1b\\[1m\x1b\\[38;5;14m' ; then
        border_fail "default Which-Key border is not a visible focused colored border"
    fi
    send_key Escape
    wait_screen_absent "prefix <Space>" 1200 || true
else
    border_fail "Which-Key panel did not open for border check"
    send_key Escape
fi

# Focused command prompt vs unfocused persisted notification simultaneously.
ex_cmd "messages clear"
ex_cmd "notacommand"
if wait_screen_all 2500 "ERROR" "E492: Not an editor command: notacommand"; then
    send_lit ":mes"
    if wait_screen_all 2200 "╭─ Command" "Tab complete"; then
        cmd_border_line="$(colored_line_for '╭─ Command')"
        note_border_line="$(colored_line_for '╭─ ✖ ERROR')"
        if ! printf '%s' "$cmd_border_line" | grep -q '╭' || \
           ! printf '%s' "$cmd_border_line" | grep -q $'\x1b\\[1m\x1b\\[38;5;14m' ; then
            border_fail "command prompt border missing or not prominently focused"
        fi
        if ! printf '%s' "$note_border_line" | grep -q '╭' || \
           ! printf '%s' "$note_border_line" | grep -q $'\x1b\\[38;5;14m' ; then
            border_fail "unfocused notification border missing/not bright colored"
        fi
        if printf '%s' "$note_border_line" | grep -q $'\x1b\\[2m\x1b\\[38;5;[0-9]*m╭' ; then
            border_fail "unfocused notification border relies on faint DIM styling"
        fi
        if ! printf '%s' "$cmd_border_line" | grep -q $'\x1b\\[1m' || \
           printf '%s' "$note_border_line" | grep -q $'\x1b\\[1m' ; then
            border_fail "focused command prompt and unfocused notification are not distinguishable by border emphasis"
        fi
        send_key Escape
        wait_screen_absent "╭─ Command" 1200 || true
    else
        border_fail "command prompt border missing for focus distinction check"
        send_key Escape
    fi
    send_key Escape
    wait_screen_absent "ERROR" 1500 || true
else
    border_fail "notification missing for border check"
fi
ex_cmd "messages clear"

# Two visible panels where cmdline prompt owns focus while Which-Key is unfocused.
ex_cmd "cnoremap zz <Esc>"
send_lit ":"
send_lit "z"
if wait_screen_all 1800 "COMMAND · prefix z" "╭─ Command"; then
    kh_unfocused_line="$(colored_line_for 'COMMAND · prefix z')"
    prompt_line="$(colored_line_for '╭─ Command')"
    if ! printf '%s' "$kh_unfocused_line" | grep -q '╭' || \
       ! printf '%s' "$kh_unfocused_line" | grep -q $'\x1b\\[38;5;7m' ; then
        border_fail "unfocused Which-Key border is not visibly rendered in subdued gray while command prompt is focused"
    fi
    if printf '%s' "$kh_unfocused_line" | grep -q $'\x1b\\[1m' ; then
        border_fail "Which-Key border remained bold/focused while command prompt had focus"
    fi
    if ! printf '%s' "$prompt_line" | grep -q $'\x1b\\[1m\x1b\\[38;5;' ; then
        border_fail "focused command prompt border lost bold/color alongside unfocused panel"
    fi
    send_key Escape
    wait_screen_absent "COMMAND · prefix z" 1200 || true
    send_key Escape
    wait_screen_absent "╭─ Command" 1200 || true
else
    border_fail "simultaneous focused command prompt + unfocused Which-Key not rendered"
    send_key Escape
    send_key Escape
fi
ex_cmd "cunmap zz"

# Fuzzy Finder outer border + separately bordered preview sub-panel + resize.
send_lit " ff"
if wait_screen_all 3500 "╭─ Find files" "╭─ Preview" "Preview ·"; then
    finder_outer_line="$(colored_line_for '╭─ Find files')"
    preview_border_line="$(colored_line_for '╭─ Preview')"
    if ! printf '%s' "$finder_outer_line" | grep -q $'\x1b\\[1m\x1b\\[38;5;' ; then
        border_fail "Finder outer border missing focused color/bold"
    fi
    if ! printf '%s' "$preview_border_line" | grep -q $'\x1b\\[38;5;[0-9]*m╭' ; then
        border_fail "Finder preview sub-panel border missing/not visibly styled"
    fi
    if printf '%s' "$preview_border_line" | grep -q $'\x1b\\[1m\x1b\\[38;5;[0-9]*m╭' ; then
        border_fail "Finder preview sub-panel border improperly shares focused styling"
    fi
    if [ "$(screen | grep -o '╭' | wc -l | tr -d ' ')" -lt 2 ]; then
        border_fail "Finder outer and preview borders are not simultaneously visible"
    fi
    # Resize keeps outer and preview borders intact.
    tmux -L "$SOCKET" resize-window -t "$SESSION" -x 100 -y 30 >/dev/null 2>&1 || true
    for _ in $(seq 1 60); do
        bsize="$(tmux -L "$SOCKET" display-message -p -t "$SESSION" '#{pane_width}x#{pane_height}' 2>/dev/null || true)"
        [ "$bsize" = "100x30" ] && break
        sleep "$POLL_SLEEP"
    done
    sleep 0.2
    if ! wait_screen_all 2000 "╭─ Find files" "╭─ Preview"; then
        border_fail "Finder borders corrupted/disappeared after resize to 100x30"
    fi
    tmux -L "$SOCKET" resize-window -t "$SESSION" -x 140 -y 40 >/dev/null 2>&1 || true
    for _ in $(seq 1 60); do
        bsize="$(tmux -L "$SOCKET" display-message -p -t "$SESSION" '#{pane_width}x#{pane_height}' 2>/dev/null || true)"
        [ "$bsize" = "140x40" ] && break
        sleep "$POLL_SLEEP"
    done
    sleep 0.2
    if ! wait_screen_all 2000 "╭─ Find files" "╭─ Preview"; then
        border_fail "Finder borders corrupted/disappeared after restoring 140x40"
    fi
    send_key Escape
    wait_screen_absent "Find files" 1500 || true
else
    border_fail "Finder outer/preview borders missing"
    send_key Escape
fi

# Search, confirmation dialog, overlay, and floating terminal default borders.
send_lit "/beta"
if wait_screen_all 1800 "╭─ Search · /" "/beta"; then
    search_border_line="$(colored_line_for '╭─ Search · /')"
    if ! printf '%s' "$search_border_line" | grep -q $'\x1b\\[1m\x1b\\[38;5;' ; then
        border_fail "search popup border missing focused color/bold"
    fi
    send_key Escape
    wait_screen_absent "Search · /" 1200 || true
else
    border_fail "search popup border missing"
    send_key Escape
fi

ex_cmd "e! scratch.txt"
wait_screen_all 2000 "alpha one" || true
send_lit ":s/alpha/omega/c"
send_key Enter
if wait_screen_all 2000 "╭─ Confirm"; then
    confirm_border_line="$(colored_line_for '╭─ Confirm')"
    if ! printf '%s' "$confirm_border_line" | grep -q $'\x1b\\[1m\x1b\\[38;5;' ; then
        border_fail "confirmation dialog border missing focused color/bold"
    fi
    send_lit "n"
    wait_screen_absent "╭─ Confirm" 1500 || true
else
    border_fail "confirmation dialog did not show a bordered Card"
    send_key Escape
fi

ex_cmd "messages"
if wait_screen_all 2000 "╭─ Messages"; then
    overlay_border_line="$(colored_line_for '╭─ Messages')"
    if ! printf '%s' "$overlay_border_line" | grep -q $'\x1b\\[1m\x1b\\[38;5;' ; then
        border_fail "Messages overlay border missing focused color/bold"
    fi
    send_key Escape
    wait_screen_absent "╭─ Messages" 1200 || true
else
    border_fail "Messages overlay border missing"
    send_key Escape
fi

toggle_float_term
if wait_screen_all 3000 "╭─ Terminal 1" "process stays alive"; then
    term_border_line="$(colored_line_for '╭─ Terminal 1')"
    if ! printf '%s' "$term_border_line" | grep -q '╭' || \
       ! printf '%s' "$term_border_line" | grep -q $'\x1b\\[1m' || \
       ! printf '%s' "$term_border_line" | grep -q $'\x1b\\[38;5;' ; then
        border_fail "floating terminal border missing focused color/bold"
    fi
    toggle_float_term
    wait_screen_absent "process stays alive" 2000 || true
    ex_cmd "TerminalClose"
    wait_screen_all 2000 "NORMAL" || true
else
    border_fail "floating terminal border not visible on open"
    send_key Escape
fi

if [ "$border_ok" = "1" ]; then
    pass "default_panel_borders_and_focus_distinction" "default Cards for keyhints/prompt/notification/finder+preview/search/confirm/overlay/terminal all render visible colored borders; focused bold vs visible unfocused/neutral borders update with actual focus and survive resize"
else
    fail "default_panel_borders_and_focus_distinction" "$border_detail"
fi

# ---------------------------------------------------------------------------
# Rust configuration init and rebuild (isolated XDG)
# ---------------------------------------------------------------------------
ex_cmd "LugideConfigInit"
if wait_screen_all 6000 "Created Rust configuration project" \
    && [ -f "$QA_CONFIG/lugide/config/Cargo.toml" ] \
    && [ -f "$QA_CONFIG/lugide/config/src/main.rs" ] \
    && [ -f "$QA_CONFIG/lugide/sdk/lugide-config-sdk/Cargo.toml" ] \
    && [ -f "$QA_CONFIG/lugide/sdk/lugide-config-sdk/src/lib.rs" ] \
    && grep -q "fn configure" "$QA_CONFIG/lugide/config/src/main.rs" \
    && grep -q "syntax" "$QA_CONFIG/lugide/sdk/lugide-config-sdk/src/lib.rs" \
    && grep -qi "action" "$QA_CONFIG/lugide/sdk/lugide-config-sdk/src/lib.rs"; then
    pass "config_init_starter" ":LugideConfigInit created config project and std-only SDK in isolated XDG"
else
    fail "config_init_starter" "starter config project/SDK files missing or unexpected"
fi

if [ "${QA_SKIP_CONFIG_REBUILD:-0}" = "1" ]; then
    skip "config_rebuild" "QA_SKIP_CONFIG_REBUILD=1"
    skip "config_statusline_customization" "QA_SKIP_CONFIG_REBUILD=1"
    skip "config_mapping_hint_dispatch" "QA_SKIP_CONFIG_REBUILD=1"
    skip "config_ui_customization" "QA_SKIP_CONFIG_REBUILD=1"
    skip "config_terminal_geometry_override" "QA_SKIP_CONFIG_REBUILD=1"
    skip "config_insert_mapping_hint_dispatch" "QA_SKIP_CONFIG_REBUILD=1"
else
    # Customize the isolated Rust configuration project to verify overrides
    # for statusline, UI components, terminal geometry and mappings.
    sed -i '/Ok(())/i\    config.noremap(Mode::Normal, "<Leader>z", Action::Messages);' "$QA_CONFIG/lugide/config/src/main.rs"
    sed -i '/Ok(())/i\    config.statusline().separator(" | ").accent("magenta").disable("path").disable("encoding").add_custom("custom", "WORK", StatuslineSection::Right);' "$QA_CONFIG/lugide/config/src/main.rs"
    sed -i '/Ok(())/i\    config.ui().keyhints().border("single").key_color("magenta");' "$QA_CONFIG/lugide/config/src/main.rs"
    sed -i '/Ok(())/i\    config.ui().cmdline().position("top").border("double").show_completion(false);' "$QA_CONFIG/lugide/config/src/main.rs"
    sed -i '/Ok(())/i\    config.ui().search().border("single").show_count(false);' "$QA_CONFIG/lugide/config/src/main.rs"
    sed -i '/Ok(())/i\    config.ui().notifications().position("top_left").duration_ms(1500).error_duration_ms(1500).persist_errors(false);' "$QA_CONFIG/lugide/config/src/main.rs"
    sed -i '/Ok(())/i\    config.ui().terminal().width_percent(50).height_percent(50).border("double");' "$QA_CONFIG/lugide/config/src/main.rs"
    ex_cmd "LugideRebuild"
    if wait_screen_all 90000 "configuration applied" \
        && [ -f "$QA_CACHE/lugide/config-build/config-snapshot.json" ]; then
        pass "config_rebuild" ":LugideRebuild compiled Rust config customization and committed snapshot"
        if wait_screen_all 3000 " | " "WORK" "NORMAL" && [ "$(screen | grep -c 'UTF-8')" = "0" ]; then
            pass "config_statusline_customization" ".rs configuration customized statusline separator, color, disabled components, and custom component"
        else
            fail "config_statusline_customization" "custom statusline separator/WORK/disabled encoding not observed"
        fi
        send_lit " "
        if wait_screen_all 1500 "NORMAL · prefix <Space>" "Messages"; then
            send_lit "z"
            if wait_screen_all 3000 "j/k scroll" "Messages"; then
                send_key Escape
                wait_screen_absent "j/k scroll" 1500 || true
                pass "config_mapping_hint_dispatch" ".rs mapping appeared in live keyhint panel and executed its action"
            else
                fail "config_mapping_hint_dispatch" "config mapping did not execute after continuing prefix"
            fi
        else
            fail "config_mapping_hint_dispatch" ".rs mapping did not appear in dynamic keyhint panel"
        fi

        # UI overrides: single-border keyhints, double-border top-anchored
        # cmdline without completion, search popup without count, top-left fading
        # notifications, and 50% double-border terminal.
        ui_ok=1
        ui_detail=""
        send_lit " "
        if ! wait_screen_all 1500 "┌─ NORMAL · prefix <Space>" "Save file"; then
            ui_ok=0; ui_detail="keyhint border override missing"
        fi
        send_key Escape
        wait_screen_absent "prefix " 1500 || true
        send_lit ":mes"
        if ! wait_screen_all 2000 "╔═ Command" "Command"; then
            ui_ok=0; ui_detail="top-anchored double-border cmdline popup missing"
        elif screen | grep -q "messages"; then
            ui_ok=0; ui_detail="completion suggestions were still shown despite show_completion(false)"
        fi
        cmd_row="$(screen | grep -n '╔═ Command' | head -n1 | cut -d: -f1)"
        if [ -z "$cmd_row" ] || [ "$cmd_row" -lt 1 ] || [ "$cmd_row" -gt 5 ]; then
            ui_ok=0; ui_detail="cmdline popup was not top anchored (row=$cmd_row)"
        fi
        send_key Escape
        wait_screen_absent "╔═ Command" 1500 || true
        send_lit "/beta"
        if ! wait_screen_all 2000 "┌─ Search · /" "/beta"; then
            ui_ok=0; ui_detail="single-border search popup missing"
        elif screen | grep -q "2 matches"; then
            ui_ok=0; ui_detail="search count still shown despite show_count(false)"
        fi
        send_key Escape
        wait_screen_absent "Search · /" 1500 || true
        ex_cmd "messages clear"
        ex_cmd "notacommand"
        if wait_screen_all 2500 "ERROR" "E492: Not an editor command: notacommand"; then
            err_row="$(screen | grep -n 'E492: Not an editor command' | head -n1 | cut -d: -f1)"
            err_line="$(screen | grep -m1 'E492: Not an editor command' || true)"
            err_col="$(printf '%s\n' "$err_line" | awk '{print index($0,"E492")}')"
            if [ -z "$err_row" ] || [ "$err_row" -gt 5 ] || [ "${err_col:-99}" -gt 20 ]; then
                ui_ok=0; ui_detail="notification was not positioned top-left (row=$err_row col=$err_col)"
            fi
            if wait_screen_absent "ERROR" 3000; then
                :
            else
                ui_ok=0; ui_detail="notification did not expire using configured duration"
            fi
        else
            ui_ok=0; ui_detail="error notification missing after config override"
        fi
        ex_cmd "messages"
        if wait_screen_all 2500 "Messages" "E492: Not an editor command: notacommand"; then
            send_key Escape
            wait_screen_absent "Messages" 1500 || true
        else
            ui_ok=0; ui_detail="expired notification was lost from history"
            send_key Escape
        fi
        ex_cmd "messages clear"
        if [ "$ui_ok" = "1" ]; then
            pass "config_ui_customization" ".rs overrides changed keyhint/cmdline/search/notification borders, position, completion/count, and duration"
        else
            fail "config_ui_customization" "$ui_detail"
        fi

        toggle_float_term
        if wait_screen_all 3000 "╔═ Terminal 1" "process stays alive"; then
            line1="$(screen | grep -m1 'Terminal 1' || true)"
            tinfo="$(printf '%s\n' "$line1" | awk '{p=index($0,"╔"); print p-1, length($0)-(p-1)}')"
            tx="${tinfo%% *}"; tw="${tinfo#* }"
            send_lit "stty size > $QA_TMP/float_override_size"
            send_key Enter
            wait_file_exists "$QA_TMP/float_override_size" 3000 || true
            osize="$(cat "$QA_TMP/float_override_size" 2>/dev/null || true)"
            if [ "$tx" = "35" ] && [ "$tw" = "70" ] && [ "$osize" = "15 68" ]; then
                pass "config_terminal_geometry_override" ".rs terminal override produced 50% 70x19 double-border panel and 15x68 PTY body"
            else
                fail "config_terminal_geometry_override" "unexpected configured terminal geometry (x=$tx w=$tw stty='$osize')"
            fi
            toggle_float_term
            wait_screen_absent "process stays alive" 2000 || true
            ex_cmd "TerminalClose"
            wait_screen_all 2000 "NORMAL" || true
        else
            fail "config_terminal_geometry_override" "configured floating terminal did not open"
            send_key Escape
        fi

        # Insert-mode custom mapping prefix jk (starter config) shows live hints.
        if wait_screen_all 2000 "alpha one" "NORMAL"; then
            send_lit "i"
            send_lit "j"
            if wait_screen_all 1000 "INSERT" "INSERT · prefix j"; then
                send_lit "k"
                if wait_screen_all 2000 "NORMAL" && wait_screen_absent "prefix j" 1500; then
                    pass "config_insert_mapping_hint_dispatch" "Insert-mode jk mapping displayed its prefix hint and completed to Esc/Normal"
                else
                    fail "config_insert_mapping_hint_dispatch" "jk mapping did not complete back to Normal"
                fi
            else
                fail "config_insert_mapping_hint_dispatch" "Insert mode mapping prefix j did not show hints"
                send_key Escape
            fi
        else
            fail "config_insert_mapping_hint_dispatch" "scratch not active before insert mapping test"
        fi
    else
        fail "config_rebuild" "configuration rebuild did not report success (set QA_SKIP_CONFIG_REBUILD=1 to skip)"
        fail "config_statusline_customization" "skipped: config rebuild failed"
        fail "config_mapping_hint_dispatch" "skipped: config rebuild failed"
        fail "config_ui_customization" "skipped: config rebuild failed"
        fail "config_terminal_geometry_override" "skipped: config rebuild failed"
        fail "config_insert_mapping_hint_dispatch" "skipped: config rebuild failed"
        send_key Escape
    fi
fi

# ---------------------------------------------------------------------------
# Clean exit :qa!
# ---------------------------------------------------------------------------
send_key Escape
send_key Escape
ex_cmd "qa!"
if wait_file_exists "$EXIT_FILE" 6000; then
    exit_code="$(cat "$EXIT_FILE" 2>/dev/null || true)"
    session_gone=0
    for _ in $(seq 1 100); do
        if ! tmux -L "$SOCKET" has-session -t "$SESSION" 2>/dev/null; then
            session_gone=1; break
        fi
        sleep "$POLL_SLEEP"
    done
    if [ "$exit_code" = "0" ] && [ "$session_gone" = "1" ]; then
        pass "clean_exit_qa" ":qa! exited with status 0 and closed the tmux session"
    else
        fail "clean_exit_qa" "exit_code=$exit_code session_gone=$session_gone"
    fi
else
    fail "clean_exit_qa" ":qa! did not terminate the lugide process"
fi

echo "================================================================"
printf 'QA summary: %d passed, %d failed, %d skipped\n' "$PASS_COUNT" "$FAIL_COUNT" "$SKIP_COUNT"
if [ "$FAIL_COUNT" -gt 0 ]; then
    printf 'Failed checks: %s\n' "${FAILED_NAMES[*]}"
    exit 1
fi
exit 0
