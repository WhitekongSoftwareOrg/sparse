use crossterm::event::{KeyCode, KeyEvent, KeyModifiers as Mod};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    NewTab,
    CloseTab,
    SelectTab(usize),
    PreviousTab,
    NextTab,
    Help,
    Background,
    SearchEngine,
    Settings,
    FocusSearch,
    HistoryBack,
    HistoryForward,
    Quit,
}

impl Action {
    pub fn from_key(key: KeyEvent) -> Option<Self> {
        use Action::*;
        let control = key.modifiers.contains(Mod::CONTROL);
        let alt = key.modifiers.contains(Mod::ALT);
        let shift = key.modifiers.contains(Mod::SHIFT);
        Some(match key.code {
            KeyCode::Char('n') if control => NewTab,
            KeyCode::Char('q') if control => CloseTab,
            KeyCode::Char(n @ '1'..='9') if control || alt => SelectTab(n as usize - '1' as usize),
            KeyCode::BackTab if control => PreviousTab,
            KeyCode::Tab if control && shift => PreviousTab,
            KeyCode::Tab if control => NextTab,
            KeyCode::Left if alt => HistoryBack,
            KeyCode::Right if alt => HistoryForward,
            KeyCode::F(5) => PreviousTab,
            KeyCode::F(6) => NextTab,
            KeyCode::F(1) => Help,
            KeyCode::F(2) => Background,
            KeyCode::F(3) => SearchEngine,
            KeyCode::F(4) => Settings,
            KeyCode::Char('l') if control => FocusSearch,
            KeyCode::Esc => Quit,
            KeyCode::Char('c' | 'd') if control => Quit,
            _ => return None,
        })
    }
}

pub const HELP: &[(&str, &str)] = &[
    ("Ctrl+N", "Abrir pestaña"),
    ("Ctrl+Q", "Cerrar pestaña"),
    ("Ctrl / Alt + 1–9", "Ir a la pestaña"),
    ("Ctrl+Tab · F6", "Pestaña siguiente"),
    ("Ctrl+Mayús+Tab · F5", "Pestaña anterior"),
    ("Ctrl+L", "Editar dirección"),
    ("Alt+← / →", "Atrás / adelante"),
    ("Tab / Intro", "Seleccionar / abrir enlace"),
    ("↑↓ / RePág / AvPág", "Desplazarse por la página"),
    ("F1", "Abrir o cerrar atajos"),
    ("F2", "Cambiar fondo"),
    ("F3", "Cambiar buscador"),
    ("F4", "Configuración"),
    ("Esc · Ctrl+C · Ctrl+D", "Salir de Sparse"),
];

// Compact labels fit the help panel even on a 30-column terminal.
pub const HELP_COMPACT: &[&str] = &[
    "Ctrl+N   Nueva",
    "Ctrl+Q   Cerrar",
    "Ctrl/Alt+1–9   Ir",
    "Ctrl+Tab/F6  Siguiente",
    "Ctrl+⇧+Tab/F5 Anterior",
    "Ctrl+L   Dirección",
    "Alt+←/→  Historial",
    "Tab/Intro  Enlaces",
    "↑↓/RePág/AvPág  Leer",
    "F1       Atajos",
    "F2       Fondo",
    "F3       Buscador",
    "F4       Ajustes",
    "Esc/Ctrl+C/D  Salir",
];
