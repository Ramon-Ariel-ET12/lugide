use lugide_search::{SearchError, SearchOptions, SearchPattern};
use std::cell::RefCell;

#[derive(Clone, Debug, Default)]
pub(crate) struct SearchState {
    pub pattern: Option<String>,
    pub last_forward: bool,
    pub suppressed: bool,
    pub history: Vec<String>,
    cache: RefCell<Option<(String, SearchOptions, SearchPattern)>>,
}

impl SearchState {
    pub(crate) fn new() -> Self {
        Self {
            pattern: None,
            last_forward: true,
            suppressed: false,
            history: Vec::new(),
            cache: RefCell::new(None),
        }
    }

    pub(crate) fn set_pattern(&mut self, raw: String, forward: bool) {
        self.pattern = Some(raw);
        self.last_forward = forward;
        self.suppressed = false;
        *self.cache.get_mut() = None;
    }

    pub(crate) fn invalidate_cache(&mut self) {
        *self.cache.get_mut() = None;
    }

    pub(crate) fn compiled(
        &self,
        opts: SearchOptions,
    ) -> Result<Option<SearchPattern>, SearchError> {
        let Some(raw) = self.pattern.clone() else {
            return Ok(None);
        };
        {
            let cache = self.cache.borrow();
            if let Some((cached_raw, cached_opts, compiled)) = cache.as_ref() {
                if *cached_raw == raw && *cached_opts == opts {
                    return Ok(Some(compiled.clone()));
                }
            }
        }
        let compiled = SearchPattern::compile(&raw, &opts)?;
        *self.cache.borrow_mut() = Some((raw, opts, compiled.clone()));
        Ok(Some(compiled))
    }

    pub(crate) fn push_history(&mut self, entry: String) {
        if entry.is_empty() {
            return;
        }
        if self.history.last().map(|s| s.as_str()) == Some(entry.as_str()) {
            return;
        }
        self.history.push(entry);
    }
}
