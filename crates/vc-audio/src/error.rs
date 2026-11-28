use std::fmt;

/// Errors from device selection and streams.
#[derive(Debug)]
pub enum AudioError {
    /// The PipeWire host could not be opened.
    HostUnavailable(String),
    /// No usable microphone was found (Bluetooth inputs are not chosen automatically).
    NoSuitableInput,
    /// No input matched the requested name.
    NoMatch(String),
    /// Building or starting a stream failed.
    Stream(String),
    /// Reading or setting the microphone volume failed.
    Volume(String),
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HostUnavailable(e) => write!(f, "PipeWire audio is not available: {e}"),
            Self::NoSuitableInput => write!(
                f,
                "no built-in or wired microphone found (Bluetooth headset mics are only used when chosen by name)"
            ),
            Self::NoMatch(w) => write!(f, "no microphone matches {w:?}"),
            Self::Stream(e) => write!(f, "audio stream failed: {e}"),
            Self::Volume(e) => write!(f, "microphone volume: {e}"),
        }
    }
}

impl std::error::Error for AudioError {}
