//! Keyboard focus for the browser: the section menu and a grid of tile rows. Pure, so it is unit tested.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Forside,
    Live,
    Guide,
    Sog,
    Konto,
    Indstillinger,
}

impl Section {
    pub const ALL: [Section; 6] = [Section::Forside, Section::Live, Section::Guide, Section::Sog, Section::Konto, Section::Indstillinger];

    pub fn label(self) -> &'static str {
        match self {
            Section::Forside => "Forside",
            Section::Live => "Live",
            Section::Guide => "Guide",
            Section::Sog => "Søg",
            Section::Konto => "Konto",
            Section::Indstillinger => "Indstillinger",
        }
    }

    pub fn index(self) -> usize {
        Section::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    /// From a CLI name: the label, case-insensitive, "sog" for Søg
    pub fn parse(name: &str) -> Option<Section> {
        let n = name.to_lowercase();
        Section::ALL.into_iter().find(|s| s.label().to_lowercase() == n || (n == "sog" && *s == Section::Sog))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Menu,
    Tile { row: usize, col: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Enter,
    Back,
    Space,
}

impl Key {
    /// GPUI's key names
    pub fn from_name(key: &str) -> Option<Key> {
        Some(match key {
            "left" => Key::Left,
            "right" => Key::Right,
            "up" => Key::Up,
            "down" => Key::Down,
            "enter" => Key::Enter,
            "escape" | "backspace" => Key::Back,
            "space" => Key::Space,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    /// Focus moved; redraw
    Moved,
    /// The menu moved to another section
    Section(Section),
    /// A tile was chosen
    Open { row: usize, col: usize },
    Back,
    TogglePause,
}

#[derive(Clone, Debug)]
pub struct Nav {
    pub section: Section,
    pub focus: Focus,
    /// The column last focused in each row, so moving up/down returns to it
    remembered: Vec<usize>,
}

impl Nav {
    pub fn new(section: Section) -> Self {
        Nav { section, focus: Focus::Menu, remembered: Vec::new() }
    }

    pub fn reset_grid(&mut self) {
        self.remembered.clear();
        self.focus = Focus::Menu;
    }

    fn col_for(&self, row: usize, rows: &[usize]) -> usize {
        self.remembered.get(row).copied().unwrap_or(0).min(rows[row].saturating_sub(1))
    }

    /// One key press. `rows` holds the number of tiles in each row of the current section.
    pub fn key(&mut self, key: Key, rows: &[usize]) -> Action {
        let first_row = rows.iter().position(|n| *n > 0);
        match (self.focus, key) {
            (_, Key::Space) => Action::TogglePause,
            (Focus::Menu, Key::Left | Key::Right) => {
                let i = self.section.index();
                let j = if key == Key::Left { i.checked_sub(1) } else { (i + 1 < Section::ALL.len()).then_some(i + 1) };
                match j {
                    Some(j) => {
                        self.section = Section::ALL[j];
                        Action::Section(self.section)
                    }
                    None => Action::None,
                }
            }
            (Focus::Menu, Key::Down | Key::Enter) => match first_row {
                Some(r) => {
                    self.focus = Focus::Tile { row: r, col: self.col_for(r, rows) };
                    Action::Moved
                }
                None => Action::None,
            },
            (Focus::Menu, Key::Up) => Action::None,
            (Focus::Menu, Key::Back) => Action::Back,
            (Focus::Tile { row, col }, Key::Left) => {
                if col == 0 {
                    return Action::None;
                }
                self.set_tile(row, col - 1);
                Action::Moved
            }
            (Focus::Tile { row, col }, Key::Right) => {
                if col + 1 >= rows.get(row).copied().unwrap_or(0) {
                    return Action::None;
                }
                self.set_tile(row, col + 1);
                Action::Moved
            }
            (Focus::Tile { row, .. }, Key::Up) => {
                match (0..row).rev().find(|r| rows[*r] > 0) {
                    Some(r) => self.set_tile(r, self.col_for(r, rows)),
                    None => self.focus = Focus::Menu,
                }
                Action::Moved
            }
            (Focus::Tile { row, .. }, Key::Down) => match (row + 1..rows.len()).find(|r| rows[*r] > 0) {
                Some(r) => {
                    self.set_tile(r, self.col_for(r, rows));
                    Action::Moved
                }
                None => Action::None,
            },
            (Focus::Tile { row, col }, Key::Enter) => Action::Open { row, col },
            (Focus::Tile { .. }, Key::Back) => {
                self.focus = Focus::Menu;
                Action::Moved
            }
        }
    }

    /// Focus a tile (also from a mouse click)
    pub fn set_tile(&mut self, row: usize, col: usize) {
        if self.remembered.len() <= row {
            self.remembered.resize(row + 1, 0);
        }
        self.remembered[row] = col;
        self.focus = Focus::Tile { row, col };
    }

    pub fn set_section(&mut self, section: Section) {
        self.section = section;
        self.reset_grid();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_moves_between_sections_and_stops_at_ends() {
        let mut n = Nav::new(Section::Forside);
        assert_eq!(n.key(Key::Left, &[]), Action::None);
        assert_eq!(n.key(Key::Right, &[]), Action::Section(Section::Live));
        for _ in 0..10 {
            n.key(Key::Right, &[]);
        }
        assert_eq!(n.section, Section::Indstillinger);
    }

    #[test]
    fn grid_navigation_remembers_columns_per_row() {
        let rows = [5, 0, 3];
        let mut n = Nav::new(Section::Forside);
        assert_eq!(n.key(Key::Down, &rows), Action::Moved);
        assert_eq!(n.focus, Focus::Tile { row: 0, col: 0 });
        n.key(Key::Right, &rows);
        n.key(Key::Right, &rows);
        n.key(Key::Right, &rows);
        assert_eq!(n.focus, Focus::Tile { row: 0, col: 3 });
        // The empty row is skipped; row 2 has 3 tiles, so the column clamps
        n.key(Key::Down, &rows);
        assert_eq!(n.focus, Focus::Tile { row: 2, col: 0 });
        n.key(Key::Right, &rows);
        n.key(Key::Right, &rows);
        assert_eq!(n.key(Key::Right, &rows), Action::None);
        n.key(Key::Up, &rows);
        assert_eq!(n.focus, Focus::Tile { row: 0, col: 3 });
        n.key(Key::Up, &rows);
        assert_eq!(n.focus, Focus::Menu);
        assert_eq!(n.key(Key::Down, &rows), Action::Moved);
        assert_eq!(n.focus, Focus::Tile { row: 0, col: 3 });
        assert_eq!(n.key(Key::Enter, &rows), Action::Open { row: 0, col: 3 });
        assert_eq!(n.key(Key::Back, &rows), Action::Moved);
        assert_eq!(n.focus, Focus::Menu);
    }

    #[test]
    fn empty_grid_keeps_focus_on_menu() {
        let mut n = Nav::new(Section::Guide);
        assert_eq!(n.key(Key::Down, &[0, 0]), Action::None);
        assert_eq!(n.focus, Focus::Menu);
        assert_eq!(n.key(Key::Space, &[]), Action::TogglePause);
    }

    #[test]
    fn names() {
        assert_eq!(Section::parse("live"), Some(Section::Live));
        assert_eq!(Section::parse("Søg"), Some(Section::Sog));
        assert_eq!(Section::parse("sog"), Some(Section::Sog));
        assert_eq!(Section::parse("nope"), None);
        assert_eq!(Key::from_name("escape"), Some(Key::Back));
        assert_eq!(Key::from_name("a"), None);
    }
}
