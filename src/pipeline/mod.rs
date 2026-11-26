use anyhow::Result;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use tracing::{error, info, warn};

use crate::audio::capture::AudioCapturer;
use crate::audio::ducking::DuckGuard;
use crate::audio::vad::{load_vad, VadEvent, VadSegmenter};
use crate::command::{RuleRewriter, TextRewriter};
use crate::config::Config;
use crate::context::{detect_active_window, WindowContext};
use crate::hotkey::TriggerEvent;
use crate::inject::{capture_selection, inject_text};
use crate::postprocess::process_transcript;
use crate::stt::{load_stt_engine, SttEngine};
use crate::ui::indicator::FloatingIndicator;
use crate::ui::tray::TrayHandle;
use crate::ui::UiState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionMode {
    Dictation,
    Command,
}

struct ActiveSession {
    mode: SessionMode,
    ctx: WindowContext,
    selected_text: Option<String>,
    _duck_guard: DuckGuard,
    capturer: AudioCapturer,
    audio_rx: mpsc::Receiver<Vec<f32>>,
    vad: VadSegmenter,
    speech_buffer: Vec<f32>,
    last_stream_at: Instant,
    stream_in_flight: bool,
}

pub async fn run_daemon(
    mut cfg: Config,
    mut trigger_rx: mpsc::Receiver<TriggerEvent>,
    status_tx: watch::Sender<String>,
    tray: Option<TrayHandle>,
) -> Result<()> {
    let models_dir = Config::models_dir();
    let mut stt: Arc<dyn SttEngine> = Arc::from(load_stt_engine(&models_dir, &cfg.stt));
    let rewriter = RuleRewriter;
    let mut indicator = FloatingIndicator::spawn(cfg.ui.show_floating_indicator);

    info!(
        stt_engine = stt.name(),
        streaming = stt.supports_streaming(),
        live_inject = cfg.stt.live_inject,
        "0xSay daemon ready"
    );

    let mut active: Option<ActiveSession> = None;
    let (partial_tx, mut partial_rx) = mpsc::channel::<String>(8);
    let (commit_tx, mut commit_rx) = mpsc::channel::<(String, WindowContext)>(8);

    let mut tick = tokio::time::interval(Duration::from_millis(20));

    loop {
        tokio::select! {
            Some(ev) = trigger_rx.recv() => {
                match ev {
                    TriggerEvent::Quit => {
                        info!("shutting down 0xSay daemon");
                        break;
                    }
                    TriggerEvent::ReloadConfig => {
                        match Config::load_or_create(None) {
                            Ok(new_cfg) => {
                                cfg = new_cfg;
                                stt = Arc::from(load_stt_engine(&models_dir, &cfg.stt));
                                info!(model = %cfg.stt.model, stt_engine = stt.name(), live_inject = cfg.stt.live_inject, "reloaded config");
                            }
                            Err(err) => warn!("failed to reload config: {err:#}"),
                        }
                    }
                    TriggerEvent::OpenSettings => {
                        crate::ui::desktop::spawn_settings_window();
                    }
                    TriggerEvent::ToggleDictation => {
                        if active.is_some() {
                            finish_session(
                                active.take().unwrap(),
                                &cfg,
                                &stt,
                                &rewriter,
                                &tray,
                                &mut indicator,
                                &status_tx,
                            ).await;
                        } else {
                            active = start_session(
                                SessionMode::Dictation,
                                &cfg,
                                &tray,
                                &mut indicator,
                                &status_tx,
                            );
                        }
                    }
                    TriggerEvent::StartDictation => {
                        if active.is_none() {
                            active = start_session(
                                SessionMode::Dictation,
                                &cfg,
                                &tray,
                                &mut indicator,
                                &status_tx,
                            );
                        }
                    }
                    TriggerEvent::StopDictation => {
                        if let Some(sess) = active.take() {
                            finish_session(
                                sess,
                                &cfg,
                                &stt,
                                &rewriter,
                                &tray,
                                &mut indicator,
                                &status_tx,
                            ).await;
                        }
                    }
                    TriggerEvent::ToggleCommand => {
                        if active.is_some() {
                            finish_session(
                                active.take().unwrap(),
                                &cfg,
                                &stt,
                                &rewriter,
                                &tray,
                                &mut indicator,
                                &status_tx,
                            ).await;
                        } else {
                            active = start_session(
                                SessionMode::Command,
                                &cfg,
                                &tray,
                                &mut indicator,
                                &status_tx,
                            );
                        }
                    }
                }
            }

            Some(partial_text) = partial_rx.recv() => {
                if let Some(sess) = active.as_mut() {
                    sess.stream_in_flight = false;
                    let ui_state = match sess.mode {
                        SessionMode::Dictation => UiState::Listening,
                        SessionMode::Command => UiState::CommandListening,
                    };
                    indicator.update(&ui_state, Some(&partial_text));
                }
            }

            Some((raw_segment, seg_ctx)) = commit_rx.recv() => {
                let processed = process_transcript(&raw_segment, &seg_ctx, &cfg.postprocess, &cfg.snippets);
                if !processed.is_empty() {
                    let to_inject = format!("{processed} ");
                    if let Err(err) = inject_text(&to_inject, &seg_ctx, &cfg.inject) {
                        warn!("live segment injection failed: {err:#}");
                    } else {
                        info!(chars = to_inject.len(), text = %to_inject, "live-injected segment");
                    }
                }
            }

            _ = tick.tick() => {
                if let Some(sess) = active.as_mut() {
                    let min_commit_samples = (cfg.audio.sample_rate as usize) / 3;
                    while let Ok(frame) = sess.audio_rx.try_recv() {
                        match sess.vad.process_frame(frame) {
                            Ok(events) => {
                                for ev in events {
                                    match ev {
                                        VadEvent::SpeechFrame(samples) => {
                                            sess.speech_buffer.extend_from_slice(&samples);
                                        }
                                        VadEvent::SpeechEnd => {
                                            if cfg.stt.live_inject
                                                && sess.mode == SessionMode::Dictation
                                                && sess.speech_buffer.len() >= min_commit_samples
                                            {
                                                let seg_samples = std::mem::take(&mut sess.speech_buffer);
                                                let ctx_clone = sess.ctx.clone();
                                                let stt_clone = Arc::clone(&stt);
                                                let c_tx = commit_tx.clone();
                                                tokio::task::spawn_blocking(move || {
                                                    if let Ok(res) = stt_clone.transcribe(&seg_samples, &ctx_clone, false) {
                                                        if !res.text.trim().is_empty() {
                                                            let _ = c_tx.blocking_send((res.text, ctx_clone));
                                                        }
                                                    }
                                                });
                                            }
                                        }
                                        VadEvent::SpeechStart => {}
                                    }
                                }
                            }
                            Err(err) => warn!("VAD error: {err}"),
                        }
                    }

                    // Near-zero-latency streaming partial transcription while speaking.
                    let stream_interval = Duration::from_millis(cfg.stt.stream_chunk_ms.max(250));
                    if stt.supports_streaming()
                        && !sess.stream_in_flight
                        && sess.speech_buffer.len() >= cfg.audio.sample_rate as usize / 2
                        && sess.last_stream_at.elapsed() >= stream_interval
                    {
                        sess.last_stream_at = Instant::now();
                        sess.stream_in_flight = true;
                        let buf_clone = sess.speech_buffer.clone();
                        let ctx_clone = sess.ctx.clone();
                        let stt_clone = Arc::clone(&stt);
                        let p_tx = partial_tx.clone();
                        tokio::task::spawn_blocking(move || {
                            if let Ok(res) = stt_clone.transcribe(&buf_clone, &ctx_clone, true) {
                                let _ = p_tx.blocking_send(res.text);
                            } else {
                                let _ = p_tx.blocking_send(String::new());
                            }
                        });
                    }
                }
            }
        }
    }

    Ok(())
}

fn start_session(
    mode: SessionMode,
    cfg: &Config,
    tray: &Option<TrayHandle>,
    indicator: &mut FloatingIndicator,
    status_tx: &watch::Sender<String>,
) -> Option<ActiveSession> {
    let ctx = detect_active_window();
    let selected_text = if mode == SessionMode::Command {
        let sel = capture_selection(&cfg.inject);
        if sel.as_deref().unwrap_or("").trim().is_empty() {
            warn!("command mode started with no highlighted text");
        }
        sel
    } else {
        None
    };

    let (audio_tx, audio_rx) = mpsc::channel::<Vec<f32>>(128);
    let capturer = match AudioCapturer::start(
        cfg.audio.input_device.clone(),
        cfg.audio.sample_rate,
        audio_tx,
    ) {
        Ok(c) => c,
        Err(err) => {
            error!("failed to start audio capture: {err:#}");
            let err_state = UiState::Error(format!("audio error: {err}"));
            set_ui_state(&err_state, tray, indicator, status_tx);
            return None;
        }
    };

    let duck_guard = DuckGuard::activate(cfg.audio.duck_audio, cfg.audio.duck_factor);
    let vad_detector = load_vad(&Config::models_dir(), cfg.stt.threads);
    let vad = VadSegmenter::new(vad_detector, &cfg.vad);

    let ui_state = match mode {
        SessionMode::Dictation => UiState::Listening,
        SessionMode::Command => UiState::CommandListening,
    };
    set_ui_state(&ui_state, tray, indicator, status_tx);
    info!(?mode, app = %ctx.app_id, category = ?ctx.category, vad = vad.detector_name(), "recording started");

    Some(ActiveSession {
        mode,
        ctx,
        selected_text,
        _duck_guard: duck_guard,
        capturer,
        audio_rx,
        vad,
        speech_buffer: Vec::new(),
        last_stream_at: Instant::now(),
        stream_in_flight: false,
    })
}

async fn finish_session(
    mut sess: ActiveSession,
    cfg: &Config,
    stt: &Arc<dyn SttEngine>,
    rewriter: &RuleRewriter,
    tray: &Option<TrayHandle>,
    indicator: &mut FloatingIndicator,
    status_tx: &watch::Sender<String>,
) {
    sess.capturer.stop();
    while let Ok(frame) = sess.audio_rx.try_recv() {
        if let Ok(events) = sess.vad.process_frame(frame) {
            for ev in events {
                if let VadEvent::SpeechFrame(samples) = ev {
                    sess.speech_buffer.extend_from_slice(&samples);
                }
            }
        }
    }
    let _ = sess.vad.flush();

    if sess.speech_buffer.is_empty() {
        info!("no speech detected");
        set_ui_state(&UiState::Idle, tray, indicator, status_tx);
        return;
    }

    set_ui_state(&UiState::Transcribing, tray, indicator, status_tx);

    let stt_clone = Arc::clone(stt);
    let ctx_clone = sess.ctx.clone();
    let samples = std::mem::take(&mut sess.speech_buffer);
    let transcript_res = tokio::task::spawn_blocking(move || {
        stt_clone.transcribe(&samples, &ctx_clone, false)
    })
    .await;

    match transcript_res {
        Ok(Ok(res)) => {
            let final_text = match sess.mode {
                SessionMode::Dictation => {
                    process_transcript(&res.text, &sess.ctx, &cfg.postprocess, &cfg.snippets)
                }
                SessionMode::Command => {
                    let source = sess.selected_text.as_deref().unwrap_or("");
                    if source.is_empty() {
                        res.text
                    } else {
                        rewriter.rewrite(source, &res.text)
                    }
                }
            };

            if !final_text.is_empty() {
                // Hide the floating pill before pasting so Wayland focus stays on the target window.
                indicator.update(&UiState::Idle, None);
                tokio::time::sleep(Duration::from_millis(50)).await;
                if let Err(err) = inject_text(&final_text, &sess.ctx, &cfg.inject) {
                    error!("text injection failed: {err:#}");
                    set_ui_state(&UiState::Error(err.to_string()), tray, indicator, status_tx);
                    return;
                }
                info!(chars = final_text.len(), text = %final_text, "injected text");
            }
            set_ui_state(&UiState::Idle, tray, indicator, status_tx);
        }
        Ok(Err(err)) => {
            error!("transcription failed: {err:#}");
            set_ui_state(&UiState::Error(err.to_string()), tray, indicator, status_tx);
        }
        Err(err) => {
            error!("transcription task panicked: {err}");
            set_ui_state(&UiState::Idle, tray, indicator, status_tx);
        }
    }
}

fn set_ui_state(
    state: &UiState,
    tray: &Option<TrayHandle>,
    indicator: &mut FloatingIndicator,
    status_tx: &watch::Sender<String>,
) {
    let _ = status_tx.send(state.label());
    if let Some(t) = tray {
        t.set_state(state.clone());
    }
    indicator.update(state, None);
}
