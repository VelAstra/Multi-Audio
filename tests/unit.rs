#[path = "unit/boundary_probes.rs"]
mod boundary_probes;
#[path = "unit/config_tests.rs"]
mod config_tests;
#[path = "unit/dsp_tests.rs"]
mod dsp_tests;
#[path = "unit/ring_buffer.rs"]
mod ring_buffer;
#[path = "unit/telemetry_tests.rs"]
mod telemetry_tests;
#[cfg(windows)]
#[path = "unit/ui_regression_tests.rs"]
mod ui_regression_tests;
