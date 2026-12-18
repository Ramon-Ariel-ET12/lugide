use crate::{BufferId, Cursor, WindowId, WindowRect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SplitDir {
    /// New window stacked above/below (changes heights).
    Horizontal,
    /// New window side by side (changes widths).
    Vertical,
}

#[derive(Clone, Debug)]
pub(crate) enum LayoutNode {
    Leaf(WindowId),
    Split {
        dir: SplitDir,
        first: Box<LayoutNode>,
        second: Box<LayoutNode>,
        ratio: f32,
    },
}

#[derive(Clone, Debug)]
pub struct Window {
    pub(crate) id: WindowId,
    pub(crate) buffer: BufferId,
    pub(crate) cursor: Cursor,
    pub(crate) desired_col: Option<usize>,
    pub(crate) top_line: usize,
    pub(crate) left_col: usize,
    pub(crate) view_width: usize,
    pub(crate) view_height: usize,
}

impl Window {
    pub(crate) fn new(id: WindowId, buffer: BufferId) -> Self {
        Self {
            id,
            buffer,
            cursor: Cursor { line: 0, col: 0 },
            desired_col: None,
            top_line: 0,
            left_col: 0,
            view_width: 80,
            view_height: 22,
        }
    }

    pub fn id(&self) -> WindowId {
        self.id
    }

    pub fn buffer_id(&self) -> BufferId {
        self.buffer
    }

    pub fn cursor(&self) -> Cursor {
        self.cursor
    }

    pub fn top_line(&self) -> usize {
        self.top_line
    }

    pub fn left_col(&self) -> usize {
        self.left_col
    }
}

impl LayoutNode {
    pub(crate) fn leaf(id: WindowId) -> Self {
        LayoutNode::Leaf(id)
    }

    pub(crate) fn contains(&self, id: WindowId) -> bool {
        match self {
            LayoutNode::Leaf(w) => *w == id,
            LayoutNode::Split { first, second, .. } => first.contains(id) || second.contains(id),
        }
    }

    pub(crate) fn split_leaf(
        &mut self,
        target: WindowId,
        new_id: WindowId,
        dir: SplitDir,
        new_first: bool,
    ) -> bool {
        match self {
            LayoutNode::Leaf(w) if *w == target => {
                let old = LayoutNode::Leaf(target);
                let new_leaf = LayoutNode::Leaf(new_id);
                let (first, second) = if new_first {
                    (Box::new(new_leaf), Box::new(old))
                } else {
                    (Box::new(old), Box::new(new_leaf))
                };
                *self = LayoutNode::Split {
                    dir,
                    first,
                    second,
                    ratio: 0.5,
                };
                true
            }
            LayoutNode::Leaf(_) => false,
            LayoutNode::Split { first, second, .. } => {
                first.split_leaf(target, new_id, dir, new_first)
                    || second.split_leaf(target, new_id, dir, new_first)
            }
        }
    }

    pub(crate) fn remove_leaf(&mut self, target: WindowId) -> bool {
        let mut found = false;
        if let Some(node) = remove_leaf_inner(self, target, &mut found) {
            if found {
                *self = node;
            }
        }
        found
    }

    pub(crate) fn place(&self, area: WindowRect, out: &mut Vec<WindowRect>) {
        match self {
            LayoutNode::Leaf(w) => out.push(WindowRect {
                window: *w,
                x: area.x,
                y: area.y,
                width: area.width,
                height: area.height,
            }),
            LayoutNode::Split {
                dir,
                first,
                second,
                ratio,
            } => match dir {
                SplitDir::Horizontal => {
                    let total = area.height;
                    if total < 2 {
                        first.place(area, out);
                        return;
                    }
                    // Reserve one row between horizontally stacked panes for a
                    // visible separator border when there is room for it.
                    let gap = axis_gap(total);
                    let (first_h, second_h) = split_axis_lengths(total, *ratio, 2, 4);
                    let first_rect = WindowRect {
                        window: 0,
                        x: area.x,
                        y: area.y,
                        width: area.width,
                        height: first_h,
                    };
                    let second_rect = WindowRect {
                        window: 0,
                        x: area.x,
                        y: area.y.saturating_add(first_h).saturating_add(gap),
                        width: area.width,
                        height: second_h,
                    };
                    first.place(first_rect, out);
                    second.place(second_rect, out);
                }
                SplitDir::Vertical => {
                    let total = area.width;
                    if total < 2 {
                        first.place(area, out);
                        return;
                    }
                    // Reserve one column between side-by-side panes for a
                    // visible separator border when there is room for it.
                    let gap = axis_gap(total);
                    let (first_w, second_w) = split_axis_lengths(total, *ratio, 4, 8);
                    let first_rect = WindowRect {
                        window: 0,
                        x: area.x,
                        y: area.y,
                        width: first_w,
                        height: area.height,
                    };
                    let second_rect = WindowRect {
                        window: 0,
                        x: area.x.saturating_add(first_w).saturating_add(gap),
                        y: area.y,
                        width: second_w,
                        height: area.height,
                    };
                    first.place(first_rect, out);
                    second.place(second_rect, out);
                }
            },
        }
    }

    pub(crate) fn resize(
        &mut self,
        target: WindowId,
        dir: SplitDir,
        amount: isize,
        absolute: bool,
        parent_axis: u16,
    ) -> bool {
        match self {
            LayoutNode::Leaf(_) => false,
            LayoutNode::Split {
                dir: sd,
                first,
                second,
                ratio,
            } => {
                let is_ancestor = first.contains(target) || second.contains(target);
                if !is_ancestor {
                    return false;
                }
                let direct_first = matches!(**first, LayoutNode::Leaf(w) if w == target);
                let direct_second = matches!(**second, LayoutNode::Leaf(w) if w == target);
                if (*sd == dir) && (direct_first || direct_second) {
                    let usable = parent_axis.saturating_sub(axis_gap(parent_axis));
                    let axis = usable as f32;
                    if axis <= 0.0 {
                        return false;
                    }
                    let new_ratio = if absolute {
                        let n = amount.max(1) as f32;
                        if direct_first {
                            n / axis
                        } else {
                            1.0 - n / axis
                        }
                    } else if direct_first {
                        *ratio + amount as f32 / axis
                    } else {
                        *ratio - amount as f32 / axis
                    };
                    *ratio = new_ratio.clamp(0.08, 0.92);
                    true
                } else {
                    // Extent of the child along the target axis, using the same
                    // separator-gap-aware lengths as `place` so resize and
                    // rendered rectangles never drift.
                    let child_axis_u16 = if *sd == dir {
                        let (first_axis, second_axis) = split_axis_lengths(
                            parent_axis,
                            *ratio,
                            if *sd == SplitDir::Horizontal { 2 } else { 4 },
                            if *sd == SplitDir::Horizontal { 4 } else { 8 },
                        );
                        if first.contains(target) {
                            first_axis
                        } else {
                            second_axis
                        }
                    } else {
                        parent_axis.max(1)
                    };
                    let go_first = first.contains(target);
                    let child = if go_first { first } else { second };
                    child.resize(target, dir, amount, absolute, child_axis_u16)
                }
            }
        }
    }

    pub(crate) fn swap_leaves(&mut self, a: WindowId, b: WindowId) -> bool {
        if a == b {
            return false;
        }
        let mut found_a = false;
        let mut found_b = false;
        self.swap_leaves_inner(a, b, &mut found_a, &mut found_b);
        found_a && found_b
    }

    fn swap_leaves_inner(
        &mut self,
        a: WindowId,
        b: WindowId,
        found_a: &mut bool,
        found_b: &mut bool,
    ) {
        match self {
            LayoutNode::Leaf(w) => {
                if *w == a {
                    *w = b;
                    *found_a = true;
                } else if *w == b {
                    *w = a;
                    *found_b = true;
                }
            }
            LayoutNode::Split { first, second, .. } => {
                first.swap_leaves_inner(a, b, found_a, found_b);
                second.swap_leaves_inner(a, b, found_a, found_b);
            }
        }
    }

    pub(crate) fn equalize(&mut self) {
        if let LayoutNode::Split {
            first,
            second,
            ratio,
            ..
        } = self
        {
            *ratio = 0.5;
            first.equalize();
            second.equalize();
        }
    }

    pub(crate) fn leaves(&self, out: &mut Vec<WindowId>) {
        match self {
            LayoutNode::Leaf(w) => out.push(*w),
            LayoutNode::Split { first, second, .. } => {
                first.leaves(out);
                second.leaves(out);
            }
        }
    }
}

/// One-cell gap reserved between adjacent panes when there is room.
pub(crate) fn axis_gap(total: u16) -> u16 {
    if total >= 3 {
        1
    } else {
        0
    }
}

/// Split a parent axis into two child extents exactly as `place` does.
pub(crate) fn split_axis_lengths(
    total: u16,
    ratio: f32,
    min_first: u16,
    min_usable: u16,
) -> (u16, u16) {
    if total < 2 {
        return (total.max(1), 0);
    }
    let gap = axis_gap(total);
    let usable = total.saturating_sub(gap).max(1);
    let min = if usable >= min_usable { min_first } else { 1 };
    let raw = ((usable as f32) * ratio).round() as u16;
    let first = raw
        .clamp(min, usable.saturating_sub(min).max(min))
        .min(usable.saturating_sub(1))
        .max(1);
    let second = usable.saturating_sub(first).max(1);
    (first, second)
}

fn remove_leaf_inner(node: &LayoutNode, target: WindowId, found: &mut bool) -> Option<LayoutNode> {
    if !node.contains(target) {
        return Some(node.clone());
    }
    match node {
        LayoutNode::Leaf(w) => {
            if *w == target {
                *found = true;
                None
            } else {
                Some(LayoutNode::Leaf(*w))
            }
        }
        LayoutNode::Split {
            dir,
            first,
            second,
            ratio,
        } => {
            let new_first = if first.contains(target) {
                remove_leaf_inner(first, target, found)
            } else {
                Some((**first).clone())
            };
            let new_second = if second.contains(target) {
                remove_leaf_inner(second, target, found)
            } else {
                Some((**second).clone())
            };
            match (new_first, new_second) {
                (Some(f), Some(s)) => Some(LayoutNode::Split {
                    dir: *dir,
                    first: Box::new(f),
                    second: Box::new(s),
                    ratio: *ratio,
                }),
                (Some(f), None) => Some(f),
                (None, Some(s)) => Some(s),
                (None, None) => None,
            }
        }
    }
}
