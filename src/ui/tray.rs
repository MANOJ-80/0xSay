use ksni::{self, TrayService};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use tracing::warn;

use crate::hotkey::TriggerEvent;

use super::UiState;

struct OxSayTray {
    state: Arc<Mutex<UiState>>,
    tx: mpsc::Sender<TriggerEvent>,
}

impl ksni::Tray for OxSayTray {
    fn id(&self) -> String {
        "0xsay".into()
    }

    fn title(&self) -> String {
        let s = self.state.lock().map(|g| g.label()).unwrap_or_default();
        format!("0xSay ({s})")
    }

    fn icon_name(&self) -> String {
        let state = self.state.lock().ok();
        match state.as_deref() {
            Some(UiState::Listening | UiState::CommandListening) => "audio-input-microphone".into(),
            Some(UiState::Transcribing) => "emblem-synchronizing".into(),
            Some(UiState::Error(_)) => "dialog-warning".into(),
            _ => "microphone-sensitivity-medium".into(),
        }
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        let tx_toggle = self.tx.clone();
        let tx_cmd = self.tx.clone();
        let tx_ui = self.tx.clone();
        let tx_quit = self.tx.clone();

        vec![
            StandardItem {
                label: "Toggle Dictation".into(),
                activate: Box::new(move |_| {
                    let _ = tx_toggle.blocking_send(TriggerEvent::ToggleDictation);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Voice-to-Edit (Command Mode)".into(),
                activate: Box::new(move |_| {
                    let _ = tx_cmd.blocking_send(TriggerEvent::ToggleCommand);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Open 0xSay Settings...".into(),
                activate: Box::new(move |_| {
                    let _ = tx_ui.blocking_send(TriggerEvent::OpenSettings);
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Quit 0xSay".into(),
                activate: Box::new(move |_| {
                    let _ = tx_quit.blocking_send(TriggerEvent::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub struct TrayHandle {
    service: ksni::Handle<OxSayTray>,
    state: Arc<Mutex<UiState>>,
}

impl TrayHandle {
    pub fn spawn(enabled: bool, tx: mpsc::Sender<TriggerEvent>) -> Option<Self> {
        if !enabled {
            return None;
        }
        let state = Arc::new(Mutex::new(UiState::Idle));
        let tray = OxSayTray {
            state: Arc::clone(&state),
            tx,
        };
        let service = TrayService::new(tray);
        let handle = service.handle();
        service.spawn();
        Some(Self {
            service: handle,
            state,
        })
    }

    pub fn set_state(&self, new_state: UiState) {
        if let Ok(mut guard) = self.state.lock() {
            *guard = new_state;
        } else {
            warn!("tray state lock poisoned");
        }
        self.service.update(|_| {});
    }
}
