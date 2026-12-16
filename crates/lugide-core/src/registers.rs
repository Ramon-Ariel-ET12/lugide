use std::collections::HashMap;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RegisterContent {
    pub text: String,
    pub linewise: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Registers {
    unnamed: RegisterContent,
    named: HashMap<char, RegisterContent>,
}

impl Registers {
    pub(crate) fn record(
        &mut self,
        register: Option<char>,
        text: String,
        linewise: bool,
        is_yank: bool,
    ) {
        if register == Some('_') {
            return;
        }
        match register {
            Some(c) if c.is_ascii_lowercase() => {
                let content = RegisterContent { text, linewise };
                self.named.insert(c, content.clone());
                self.unnamed = content;
            }
            Some(c) if c.is_ascii_uppercase() => {
                let lower = c.to_ascii_lowercase();
                let content = self.append_content(lower, text, linewise);
                self.named.insert(lower, content.clone());
                self.unnamed = content;
            }
            Some('0') if is_yank => {
                let content = RegisterContent { text, linewise };
                self.named.insert('0', content.clone());
                self.unnamed = content;
            }
            Some(c @ ('0'..='9')) => {
                // Numbered registers beyond 0 are treated as named storage.
                let content = RegisterContent { text, linewise };
                self.named.insert(c, content.clone());
                self.unnamed = content;
            }
            _ => {
                let content = RegisterContent { text, linewise };
                self.unnamed = content;
                if is_yank {
                    self.named.insert('0', self.unnamed.clone());
                }
            }
        }
    }

    fn append_content(&self, lower: char, new_text: String, new_linewise: bool) -> RegisterContent {
        if let Some(existing) = self.named.get(&lower) {
            let linewise = existing.linewise || new_linewise;
            let mut text = existing.text.clone();
            if linewise {
                if !text.is_empty() && !new_text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&new_text);
            } else {
                text.push_str(&new_text);
            }
            RegisterContent { text, linewise }
        } else {
            RegisterContent {
                text: new_text,
                linewise: new_linewise,
            }
        }
    }

    pub(crate) fn read(&self, register: Option<char>) -> Option<RegisterContent> {
        match register {
            None | Some('"') | Some('+') | Some('*') => {
                if self.unnamed.text.is_empty() && !self.unnamed.linewise {
                    None
                } else {
                    Some(self.unnamed.clone())
                }
            }
            Some('_') => None,
            Some('-') => {
                if self.unnamed.linewise || self.unnamed.text.is_empty() {
                    None
                } else {
                    Some(self.unnamed.clone())
                }
            }
            Some(c) if c.is_ascii_uppercase() => self.named.get(&c.to_ascii_lowercase()).cloned(),
            Some(c) => self.named.get(&c).cloned(),
        }
    }
}
