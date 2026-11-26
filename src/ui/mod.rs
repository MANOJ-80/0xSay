pub mod desktop;
pub mod indicator;
pub mod tray;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiState {
    Idle,
    Listening,
    CommandListening,
    Transcribing,
    Error(String),
}

impl UiState {
    pub fn label(&self) -> String {
        match self {
            UiState::Idle => "idle".to_string(),
            UiState::Listening => "listening".to_string(),
            UiState::CommandListening => "command".to_string(),
            UiState::Transcribing => "transcribing".to_string(),
            UiState::Error(msg) => format!("error: {msg}"),
        }
    }
}
