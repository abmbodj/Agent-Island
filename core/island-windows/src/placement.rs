#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect { pub left: i32, pub top: i32, pub right: i32, pub bottom: i32 }

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }
}

#[derive(Clone, Copy)]
pub struct Size { pub width: i32, pub height: i32 }

impl Size {
    pub const fn new(width: i32, height: i32) -> Self { Self { width, height } }
}

/// Anchor to the reserved taskbar edge, or the bottom when no edge is reserved.
pub fn place(monitor: Rect, work: Rect, size: Size) -> Rect {
    let width = size.width.clamp(0, (work.right - work.left).max(0));
    let height = size.height.clamp(0, (work.bottom - work.top).max(0));
    let left_gap = (work.left - monitor.left).max(0);
    let right_gap = (monitor.right - work.right).max(0);
    let top_gap = (work.top - monitor.top).max(0);
    let bottom_gap = (monitor.bottom - work.bottom).max(0);
    let largest = left_gap.max(right_gap).max(top_gap).max(bottom_gap);
    let (x, y) = if largest > 0 && largest == left_gap {
        (work.left, work.top + (work.bottom - work.top - height) / 2)
    } else if largest > 0 && largest == right_gap {
        (work.right - width, work.top + (work.bottom - work.top - height) / 2)
    } else if largest > 0 && largest == top_gap {
        (work.left + (work.right - work.left - width) / 2, work.top)
    } else {
        (work.left + (work.right - work.left - width) / 2, work.bottom - height)
    };
    Rect::new(x, y, x + width, y + height)
}

#[cfg(test)]
mod tests {
    use super::{place, Rect, Size};

    #[test]
    fn sits_above_a_bottom_taskbar_on_the_selected_monitor() {
        let monitor = Rect::new(1920, 0, 3840, 1080);
        let work = Rect::new(1920, 0, 3840, 1040);
        assert_eq!(place(monitor, work, Size::new(300, 50)), Rect::new(2730, 990, 3030, 1040));
    }

    #[test]
    fn sits_below_a_top_taskbar() {
        let monitor = Rect::new(0, 0, 1920, 1080);
        let work = Rect::new(0, 40, 1920, 1080);
        assert_eq!(place(monitor, work, Size::new(300, 50)), Rect::new(810, 40, 1110, 90));
    }

    #[test]
    fn sits_to_the_left_of_a_right_taskbar() {
        let monitor = Rect::new(0, 0, 1920, 1080);
        let work = Rect::new(0, 0, 1880, 1080);
        assert_eq!(place(monitor, work, Size::new(300, 50)), Rect::new(1580, 515, 1880, 565));
    }

    #[test]
    fn falls_back_to_the_bottom_without_a_reserved_edge() {
        let area = Rect::new(0, 0, 1920, 1080);
        assert_eq!(place(area, area, Size::new(300, 50)), Rect::new(810, 1030, 1110, 1080));
    }

    #[test]
    fn stays_inside_small_work_areas() {
        let monitor = Rect::new(-200, -100, 0, 100);
        let work = Rect::new(-180, -100, 0, 100);
        assert_eq!(place(monitor, work, Size::new(300, 300)), work);
    }
}
