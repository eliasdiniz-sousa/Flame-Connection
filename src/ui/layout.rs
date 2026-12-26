use eframe::egui::Vec2;

/// Adaptive layout tiers driven by current window dimensions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutMode {
    /// Full desktop experience (`w >= 780 && h >= 520`): hover-to-expand sidebar + 2-column dashboard.
    Desktop,
    /// Compact / square-ish window (`460 <= w < 780` or `h < 520`): top header + segmented tabs.
    SquareCompact,
    /// Narrow / mobile-like window (`w < 460`): compact top bar + bottom navigation bar.
    MobileNarrow,
}

impl LayoutMode {
    pub fn from_size(size: Vec2) -> Self {
        if size.x < 460.0 {
            LayoutMode::MobileNarrow
        } else if size.x < 780.0 || size.y < 520.0 {
            LayoutMode::SquareCompact
        } else {
            LayoutMode::Desktop
        }
    }

    pub fn is_mobile(self) -> bool {
        self == LayoutMode::MobileNarrow
    }

    pub fn is_compact(self) -> bool {
        self != LayoutMode::Desktop
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_responsive_breakpoints() {
        assert_eq!(LayoutMode::from_size(Vec2::new(340.0, 400.0)), LayoutMode::MobileNarrow);
        assert_eq!(LayoutMode::from_size(Vec2::new(459.0, 720.0)), LayoutMode::MobileNarrow);
        assert_eq!(LayoutMode::from_size(Vec2::new(460.0, 500.0)), LayoutMode::SquareCompact);
        assert_eq!(LayoutMode::from_size(Vec2::new(620.0, 600.0)), LayoutMode::SquareCompact);
        assert_eq!(LayoutMode::from_size(Vec2::new(900.0, 480.0)), LayoutMode::SquareCompact);
        assert_eq!(LayoutMode::from_size(Vec2::new(780.0, 520.0)), LayoutMode::Desktop);
        assert_eq!(LayoutMode::from_size(Vec2::new(1040.0, 680.0)), LayoutMode::Desktop);
    }
}
