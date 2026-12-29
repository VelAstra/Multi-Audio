#[cfg(windows)]
pub mod capture;
#[cfg(windows)]
pub mod com;
#[cfg(windows)]
pub mod control;
#[cfg(windows)]
pub mod discovery;
#[cfg(windows)]
pub mod hotplug;
pub mod linux;
#[cfg(windows)]
pub mod render;

#[cfg(windows)]
mod win_engine {
    use crate::audio_engine::com::WinEvent;
    use crate::audio_engine::control::spawn_control_thread;
    use crate::core::types::{AppConfig, EngineCommand, EngineEvent, SharedTelemetryTable};
    use std::fmt;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{self, Receiver, SyncSender};
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;

    #[derive(Debug)]
    pub enum EngineError {
        ComInitFailed(i32),
        ThreadSpawnFailed(String),
        DeviceEnumerationFailed(i32),
        EventCreationFailed(i32),
    }

    impl fmt::Display for EngineError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                Self::ComInitFailed(hr) => {
                    write!(f, "COM MTA initialization failed (HRESULT 0x{hr:08x})")
                }
                Self::ThreadSpawnFailed(msg) => {
                    write!(f, "failed to spawn audio engine thread: {msg}")
                }
                Self::DeviceEnumerationFailed(hr) => {
                    write!(f, "audio device enumeration failed (HRESULT 0x{hr:08x})")
                }
                Self::EventCreationFailed(hr) => {
                    write!(f, "Win32 event creation failed (HRESULT 0x{hr:08x})")
                }
            }
        }
    }

    impl std::error::Error for EngineError {}

    pub struct EngineController {
        telemetry: Arc<SharedTelemetryTable>,
        cmd_tx: SyncSender<EngineCommand>,
        event_rx: Mutex<Receiver<EngineEvent>>,
        wake_event: Arc<WinEvent>,
        shutdown_flag: Arc<AtomicBool>,
        join_handle: Mutex<Option<JoinHandle<()>>>,
    }

    impl EngineController {
        pub fn telemetry(&self) -> &Arc<SharedTelemetryTable> {
            &self.telemetry
        }

        pub fn send_command(&self, cmd: EngineCommand) {
            if matches!(cmd, EngineCommand::Shutdown) {
                self.shutdown_flag.store(true, Ordering::Release);
            }
            let _ = self.cmd_tx.try_send(cmd);
            self.wake_event.set();
        }

        pub fn try_recv_event(&self) -> Option<EngineEvent> {
            let rx = self.event_rx.lock().ok()?;
            rx.try_recv().ok()
        }

        pub fn shutdown(self) {
            self.shutdown_inner();
        }

        fn shutdown_inner(&self) {
            self.shutdown_flag.store(true, Ordering::Release);
            let _ = self.cmd_tx.try_send(EngineCommand::Shutdown);
            self.wake_event.set();

            if let Ok(mut guard) = self.join_handle.lock() {
                if let Some(handle) = guard.take() {
                    let _ = handle.join();
                }
            }
        }
    }

    impl Drop for EngineController {
        fn drop(&mut self) {
            self.shutdown_inner();
        }
    }

    pub fn start_engine(initial_config: &AppConfig) -> Result<EngineController, EngineError> {
        let telemetry = Arc::new(SharedTelemetryTable::new(48_000));
        telemetry
            .master
            .master_muted
            .store(initial_config.master_muted, Ordering::Relaxed);
        let (cmd_tx, cmd_rx) = mpsc::sync_channel::<EngineCommand>(1024);
        let (event_tx, event_rx) = mpsc::sync_channel::<EngineEvent>(2048);
        let shutdown_flag = Arc::new(AtomicBool::new(false));

        let spawned = spawn_control_thread(
            initial_config.clone(),
            Arc::clone(&telemetry),
            cmd_rx,
            event_tx,
            Arc::clone(&shutdown_flag),
        )?;

        Ok(EngineController {
            telemetry,
            cmd_tx,
            event_rx: Mutex::new(event_rx),
            wake_event: spawned.wake_event,
            shutdown_flag,
            join_handle: Mutex::new(Some(spawned.join_handle)),
        })
    }

    const _: fn() = || {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<EngineController>();
    };
}

#[cfg(windows)]
pub use win_engine::{start_engine, EngineController, EngineError};
