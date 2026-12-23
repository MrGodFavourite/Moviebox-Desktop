use crate::tui::action::Action;
use crossterm::event::{Event as CrosstermEvent, KeyEventKind};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use tokio::sync::{Notify, mpsc};

pub struct EventHandler {
    receiver: mpsc::Receiver<Action>,
    tick_active: Arc<AtomicBool>,
    tick_wake: Arc<Notify>,
}

impl EventHandler {
    pub fn new(tick_rate: Duration) -> Self {
        let (sender, receiver) = mpsc::channel(128);
        let event_sender = sender.clone();
        let tick_active = Arc::new(AtomicBool::new(true));
        let tick_wake = Arc::new(Notify::new());
        let tick_active_bg = Arc::clone(&tick_active);
        let tick_wake_bg = Arc::clone(&tick_wake);

        tokio::spawn({
            let signal_sender = sender.clone();
            async move {
                while tokio::signal::ctrl_c().await.is_ok() {
                    if signal_sender.send(Action::Quit).await.is_err() {
                        break;
                    }
                }
            }
        });
        #[cfg(unix)]
        tokio::spawn({
            let signal_sender = sender.clone();
            async move {
                use tokio::signal::unix::{SignalKind, signal};
                let mut sigterm = match signal(SignalKind::terminate()) {
                    Ok(s) => s,
                    Err(_) => return,
                };
                let mut sighup = match signal(SignalKind::hangup()) {
                    Ok(s) => s,
                    Err(_) => return,
                };
                tokio::select! {
                    _ = sigterm.recv() => {}
                    _ = sighup.recv() => {}
                }
                let _ = signal_sender.send(Action::Quit).await;
            }
        });

        tokio::spawn(async move {
            let mut tick_interval = tokio::time::interval(tick_rate);
            tick_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut reader = crossterm::event::EventStream::new();
            use futures::StreamExt;

            loop {
                let active = tick_active_bg.load(Ordering::Relaxed);
                tokio::select! {
                    _ = tick_interval.tick(), if active => {
                        if event_sender.is_closed() {
                            break;
                        }
                        let _ = event_sender.try_send(Action::Tick);
                    }
                    _ = tick_wake_bg.notified(), if !active => {
                        tick_interval.reset();
                    }
                    event_opt = reader.next() => {
                        let Some(event) = event_opt else { break; };
                        if event_sender.is_closed() {
                            break;
                        }
                        match event {
                            Ok(CrosstermEvent::Key(key)) => {
                                if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) {
                                    let _ = event_sender.send(Action::Key(key)).await;
                                }
                            }
                            Ok(CrosstermEvent::Mouse(mouse)) => {
                                match mouse.kind {
                                    crossterm::event::MouseEventKind::ScrollUp => {
                                        let _ = event_sender
                                            .send(Action::WheelScroll { up: true })
                                            .await;
                                    }
                                    crossterm::event::MouseEventKind::ScrollDown => {
                                        let _ = event_sender
                                            .send(Action::WheelScroll { up: false })
                                            .await;
                                    }
                                    crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left) => {
                                        let _ = event_sender.send(Action::MouseClick(mouse.column, mouse.row)).await;
                                    }
                                    _ => {}
                                }
                            }
                            Ok(CrosstermEvent::FocusGained) | Ok(CrosstermEvent::FocusLost) => {
                                let _ = event_sender.send(Action::FocusChange).await;
                            }
                            Ok(CrosstermEvent::Resize(w, h)) => {
                                let _ = event_sender.send(Action::Resize(w, h)).await;
                            }
                            Err(error) => {
                                if error.kind() == std::io::ErrorKind::Interrupted {
                                    continue;
                                }
                                log::warn!("terminal input error: {error}");
                                tokio::time::sleep(Duration::from_millis(50)).await;
                            }
                            _ => {}
                        }
                    }
                }
            }
        });

        Self {
            receiver,
            tick_active,
            tick_wake,
        }
    }

    pub fn set_tick_active(&self, active: bool) {
        let prev = self.tick_active.swap(active, Ordering::Relaxed);
        if active && !prev {
            self.tick_wake.notify_one();
        }
    }

    pub async fn next(&mut self) -> Option<Action> {
        self.receiver.recv().await
    }

    pub fn try_recv(&mut self) -> Result<Action, mpsc::error::TryRecvError> {
        self.receiver.try_recv()
    }
}
