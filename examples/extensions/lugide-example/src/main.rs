use lugide_extension_sdk::{
    run_extension, Context, Event, ExtError, Extension, LogLevel, TextEdit,
};

#[derive(Default)]
struct ExampleExtension {
    saved_events: usize,
}

impl Extension for ExampleExtension {
    fn setup(&mut self, ctx: &mut Context) -> Result<(), ExtError> {
        ctx.register_command(
            "LugideExampleWordCount",
            "Show line, word, and character counts for the active buffer",
        );
        ctx.register_command(
            "LugideExampleAppend",
            "Append a greeting line to the active buffer",
        );
        ctx.register_mapping(
            "normal",
            "<Leader>le",
            ":LugideExampleWordCount<CR>",
            true,
        );
        ctx.subscribe("buffer_saved");
        Ok(())
    }

    fn on_command(
        &mut self,
        ctx: &mut Context,
        name: &str,
        args: &[String],
    ) -> Result<(), ExtError> {
        let _ = args;
        match name {
            "LugideExampleWordCount" => self.word_count(ctx),
            "LugideExampleAppend" => self.append_line(ctx),
            other => Err(ExtError::msg(format!("unknown command: {other}"))),
        }
    }

    fn on_event(&mut self, _ctx: &mut Context, event: &Event) -> Result<(), ExtError> {
        if event.name == "buffer_saved" {
            self.saved_events = self.saved_events.saturating_add(1);
        }
        Ok(())
    }
}

impl ExampleExtension {
    fn word_count(&mut self, ctx: &mut Context) -> Result<(), ExtError> {
        let text = ctx.buffer_text()?;
        let lines = text.lines().count();
        let words = text.split_whitespace().count();
        let chars = text.chars().count();
        ctx.notify(
            LogLevel::Info,
            &format!("LugideExample: {lines} lines, {words} words, {chars} chars"),
        );
        Ok(())
    }

    fn append_line(&mut self, ctx: &mut Context) -> Result<(), ExtError> {
        if ctx.active_buffer().is_none() {
            ctx.notify(LogLevel::Warning, "LugideExample: no active buffer");
            return Ok(());
        }
        let text = ctx.buffer_text()?;
        let insert = if text.is_empty() {
            TextEdit {
                start_line: 1,
                start_col: 1,
                end_line: 1,
                end_col: 1,
                text: "Hello from lugide-example".to_string(),
            }
        } else {
            let lines: Vec<&str> = text.split('\n').collect();
            let line_count = lines.len().max(1);
            let last_len = lines
                .last()
                .map(|line| line.chars().count())
                .unwrap_or(0);
            TextEdit {
                start_line: line_count,
                start_col: last_len + 1,
                end_line: line_count,
                end_col: last_len + 1,
                text: "\nHello from lugide-example".to_string(),
            }
        };
        ctx.apply_edits(vec![insert])?;
        ctx.notify(LogLevel::Info, "LugideExample: appended greeting");
        Ok(())
    }
}

fn main() {
    if let Err(error) = run_extension(ExampleExtension::default()) {
        eprintln!("lugide-example: {error}");
        std::process::exit(1);
    }
}
