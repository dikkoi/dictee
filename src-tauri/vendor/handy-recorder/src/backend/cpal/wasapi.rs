//! The WASAPI capture buffer: 500 ms of headroom when the device accepts it.

use std::sync::{Arc, Mutex};

use super::{DataCallback, DeviceFormat, ErrorCallback, build_any};

/// Builds the stream with a 500 ms capture buffer, which keeps bursty RDP
/// audio from overrunning, and falls back to the device's default buffer
/// when WASAPI rejects it. Some devices and Windows builds fail
/// `IAudioClient::Initialize` with `E_INVALIDARG` for a fixed buffer
/// duration on an event-driven shared-mode stream, Remote Audio included.
pub(super) fn build_with_headroom(
    device: &cpal::Device,
    format: DeviceFormat,
    config: cpal::StreamConfig,
    data: DataCallback,
    error: ErrorCallback,
) -> Result<cpal::Stream, cpal::Error> {
    build_with_buffer_fallback(config, data, error, |config, data, error| {
        build_any(device, format, config, data, error)
    })
}

fn build_with_buffer_fallback<S>(
    config: cpal::StreamConfig,
    data: DataCallback,
    error: ErrorCallback,
    mut build: impl FnMut(cpal::StreamConfig, DataCallback, ErrorCallback) -> Result<S, cpal::Error>,
) -> Result<S, cpal::Error> {
    // Callbacks still use the device period. Do not clamp to the reported
    // buffer range: Remote Audio reports only the device period, not the
    // shared-mode buffer capacity.
    let frames = config.sample_rate / 2;
    log::debug!("requesting {frames}-frame (500 ms) capture buffer from WASAPI");
    let mut fixed = config;
    fixed.buffer_size = cpal::BufferSize::Fixed(frames);

    let data = Arc::new(Mutex::new(Some(data)));
    let error = Arc::new(Mutex::new(Some(error)));
    let rejected = match build(fixed, lend_data(&data), lend_error(&error)) {
        Ok(stream) => return Ok(stream),
        Err(e) => e,
    };

    // A failed build has dropped the lent callbacks, so the slots are ours again.
    let (Some(data), Some(error)) = (reclaim(data), reclaim(error)) else {
        return Err(rejected);
    };
    log::warn!("WASAPI rejected the 500 ms capture buffer ({rejected}); using the default buffer");
    build(config, data, error)
}

/// Takes the callback back once nothing else holds the slot.
fn reclaim<T>(slot: Arc<Mutex<Option<T>>>) -> Option<T> {
    Arc::try_unwrap(slot).ok()?.into_inner().ok()?
}

/// Lends `slot`'s callback to a build that may fail. The audio thread takes
/// it from the slot on its first call, the only time it locks.
fn lend_data(slot: &Arc<Mutex<Option<DataCallback>>>) -> DataCallback {
    let slot = Arc::clone(slot);
    let mut data = None;
    Box::new(move |input| {
        if data.is_none() {
            data = slot.lock().ok().and_then(|mut s| s.take());
        }
        if let Some(data) = &mut data {
            data(input);
        }
    })
}

/// [`lend_data`] for the error callback.
fn lend_error(slot: &Arc<Mutex<Option<ErrorCallback>>>) -> ErrorCallback {
    let slot = Arc::clone(slot);
    let mut error = None;
    Box::new(move |e| {
        if error.is_none() {
            error = slot.lock().ok().and_then(|mut s| s.take());
        }
        if let Some(error) = &mut error {
            error(e);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{BackendError, BackendErrorKind, InputData};
    use std::sync::mpsc;

    #[test]
    fn rejected_fixed_buffer_retries_default_with_both_callbacks() {
        let (sample_tx, sample_rx) = mpsc::channel();
        let (error_tx, error_rx) = mpsc::channel();
        let config = cpal::StreamConfig {
            sample_rate: 48_000,
            channels: 2,
            buffer_size: cpal::BufferSize::Default,
        };
        let mut attempts = Vec::new();
        build_with_buffer_fallback(
            config,
            Box::new(move |input| {
                let InputData::F32(samples) = input else {
                    panic!("unexpected sample format");
                };
                sample_tx.send(samples.to_vec()).unwrap();
            }),
            Box::new(move |error| error_tx.send(error.kind).unwrap()),
            |requested, mut data, mut error| {
                assert_eq!(requested.sample_rate, config.sample_rate);
                assert_eq!(requested.channels, config.channels);
                attempts.push(requested.buffer_size);
                if attempts.len() == 1 {
                    return Err(cpal::ErrorKind::InvalidInput.into());
                }
                data(InputData::F32(&[0.25, 0.5]));
                error(BackendError::new(
                    BackendErrorKind::Xrun,
                    "test discontinuity",
                ));
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(
            attempts,
            [cpal::BufferSize::Fixed(24_000), cpal::BufferSize::Default]
        );
        assert_eq!(sample_rx.try_recv().unwrap(), [0.25, 0.5]);
        assert_eq!(error_rx.try_recv().unwrap(), BackendErrorKind::Xrun);
    }
}
