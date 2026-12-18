use std::sync::atomic::{AtomicBool, Ordering};

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

use crate::types::{FinderItem, FinderMatch};

/// Score and rank `items` for `query`. Returns `None` when cancelled or when
/// `is_stale` reports that a newer query has superseded this computation.
pub(crate) fn compute_matches<F>(
    items: &[FinderItem],
    query: &str,
    limit: usize,
    cancel: &AtomicBool,
    mut is_stale: F,
) -> Option<Vec<FinderMatch>>
where
    F: FnMut() -> bool,
{
    if cancel.load(Ordering::Relaxed) || is_stale() {
        return None;
    }
    if limit == 0 {
        return Some(Vec::new());
    }

    if query.is_empty() {
        let mut results = Vec::with_capacity(items.len().min(limit));
        for (index, item) in items.iter().enumerate() {
            if index % 128 == 0 && (cancel.load(Ordering::Relaxed) || is_stale()) {
                return None;
            }
            if results.len() >= limit {
                break;
            }
            results.push(FinderMatch {
                item: item.clone(),
                score: 0,
                indices: Vec::new(),
                subtitle_indices: Vec::new(),
            });
        }
        return Some(results);
    }

    let mut matcher = Matcher::new(Config::DEFAULT);
    let pattern = Pattern::parse(query, CaseMatching::Smart, Normalization::Never);
    let mut scratch = Vec::new();
    let mut scored: Vec<(usize, u32)> = Vec::new();

    for (index, item) in items.iter().enumerate() {
        if index % 128 == 0 && (cancel.load(Ordering::Relaxed) || is_stale()) {
            return None;
        }
        let haystack = Utf32Str::new(&item.title, &mut scratch);
        if let Some(score) = pattern.score(haystack, &mut matcher) {
            scored.push((index, score));
        }
    }

    scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    scored.truncate(limit);

    let mut results = Vec::with_capacity(scored.len());
    for (index, score) in scored {
        if cancel.load(Ordering::Relaxed) || is_stale() {
            return None;
        }
        let item = &items[index];
        let haystack = Utf32Str::new(&item.title, &mut scratch);
        let mut nucleo_indices = Vec::new();
        let found = pattern
            .indices(haystack, &mut matcher, &mut nucleo_indices)
            .is_some();
        let mut indices: Vec<u32> = if found { nucleo_indices } else { Vec::new() };
        indices.sort_unstable();
        indices.dedup();
        results.push(FinderMatch {
            item: item.clone(),
            score,
            indices,
            subtitle_indices: Vec::new(),
        });
    }
    Some(results)
}
