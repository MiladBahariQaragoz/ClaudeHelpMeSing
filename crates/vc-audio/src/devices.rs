//! Microphone discovery and selection.

use crate::error::AudioError;
use cpal::traits::{DeviceTrait, HostTrait};

/// A capture-capable PipeWire node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputInfo {
    /// PipeWire node name, for example `alsa_input.pci-0000_00_1f.3.analog-stereo`. Stable across
    /// reboots; this is what gets logged.
    pub node_name: String,
    /// Human-readable description, for example `Built-in Audio Analog Stereo`.
    pub description: String,
}

impl InputInfo {
    /// Bluetooth headset microphones: narrowband codecs, unusable for tone analysis.
    pub fn is_bluetooth(&self) -> bool {
        self.node_name.starts_with("bluez_")
    }

    /// The laptop's own analog microphone input.
    pub fn is_builtin_analog(&self) -> bool {
        self.node_name.starts_with("alsa_input.") && self.node_name.contains("analog")
    }

    /// Real capture nodes only: not output monitors and not the host's "default" placeholders.
    fn is_real_input(&self) -> bool {
        let n = &self.node_name;
        !(n.ends_with("_default") || n.contains("_output") || n.ends_with(".monitor"))
    }
}

pub(crate) fn host() -> Result<cpal::Host, AudioError> {
    cpal::host_from_id(cpal::HostId::PipeWire).map_err(|e| AudioError::HostUnavailable(e.to_string()))
}

/// Lists real capture nodes (monitors of outputs and placeholder devices are left out).
pub fn list_inputs() -> Result<Vec<InputInfo>, AudioError> {
    let devices = host()?.input_devices().map_err(|e| AudioError::HostUnavailable(e.to_string()))?;
    Ok(devices
        .filter_map(|d| {
            let node_name = d.id().ok()?.id().to_string();
            let description = d.description().map(|x| x.name().to_string()).unwrap_or_default();
            Some(InputInfo { node_name, description })
        })
        .filter(InputInfo::is_real_input)
        .collect())
}

/// Picks the microphone to use.
///
/// - `wanted = Some(text)`: the first input whose node name or description contains `text`
///   (case-insensitive). This is the only way a Bluetooth input gets chosen.
/// - `wanted = None`: the built-in analog mic, else the first other non-Bluetooth input, else an
///   error. Never a Bluetooth mic.
pub fn select_input<'a>(inputs: &'a [InputInfo], wanted: Option<&str>) -> Result<&'a InputInfo, AudioError> {
    let real = || inputs.iter().filter(|i| i.is_real_input());
    match wanted {
        Some(w) => {
            let w_lower = w.to_lowercase();
            real()
                .find(|i| {
                    i.node_name.to_lowercase().contains(&w_lower)
                        || i.description.to_lowercase().contains(&w_lower)
                })
                .ok_or_else(|| AudioError::NoMatch(w.to_string()))
        }
        None => real()
            .find(|i| i.is_builtin_analog())
            .or_else(|| real().find(|i| !i.is_bluetooth()))
            .ok_or(AudioError::NoSuitableInput),
    }
}

/// Finds the cpal device for a node name.
pub(crate) fn device_for(node_name: &str) -> Result<cpal::Device, AudioError> {
    let devices = host()?.input_devices().map_err(|e| AudioError::HostUnavailable(e.to_string()))?;
    devices
        .into_iter()
        .find(|d| d.id().is_ok_and(|id| id.id() == node_name))
        .ok_or_else(|| AudioError::NoMatch(node_name.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(node: &str, desc: &str) -> InputInfo {
        InputInfo { node_name: node.into(), description: desc.into() }
    }

    /// The device list seen on the development laptop with AirPods connected (spike S1).
    fn laptop_with_airpods() -> Vec<InputInfo> {
        vec![
            info("input_default", "default_input"),
            info("alsa_output.pci-0000_00_1f.3.analog-stereo", "Built-in Audio Analog Stereo"),
            info("bluez_input.38:04:84:CC:E4:98", "AirPods"),
            info("alsa_input.pci-0000_00_1f.3.analog-stereo", "Built-in Audio Analog Stereo"),
        ]
    }

    #[test]
    fn auto_picks_builtin_mic_even_when_airpods_come_first() {
        let list = laptop_with_airpods();
        let chosen = select_input(&list, None).unwrap();
        assert_eq!(chosen.node_name, "alsa_input.pci-0000_00_1f.3.analog-stereo");
    }

    #[test]
    fn auto_never_picks_bluetooth() {
        let list = vec![info("bluez_input.38:04:84:CC:E4:98", "AirPods")];
        assert!(matches!(select_input(&list, None), Err(AudioError::NoSuitableInput)));
    }

    #[test]
    fn auto_falls_back_to_other_wired_inputs() {
        let list = vec![
            info("bluez_input.1", "AirPods"),
            info("alsa_input.usb-Focusrite_Scarlett-00.pro-input-0", "Scarlett 2i2"),
        ];
        assert_eq!(select_input(&list, None).unwrap().description, "Scarlett 2i2");
    }

    #[test]
    fn named_choice_can_pick_bluetooth_and_ignores_outputs() {
        let list = laptop_with_airpods();
        assert!(select_input(&list, Some("airpods")).unwrap().is_bluetooth());
        // "Built-in" also matches the output monitor; outputs must be skipped.
        assert!(select_input(&list, Some("Built-in")).unwrap().node_name.starts_with("alsa_input"));
        assert!(matches!(select_input(&list, Some("nope")), Err(AudioError::NoMatch(_))));
    }
}
