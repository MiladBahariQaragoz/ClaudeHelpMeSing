//! Mic inputs that process the sound before the app sees it (P2-18). Echo cancelling, noise
//! suppression and automatic gain control change the level and the tone of the voice on their own,
//! which breaks loudness, onset, CPPS and breath measures. They are found from the PipeWire node's
//! name and description and, when `pactl` is available, its properties.

use std::collections::BTreeMap;

/// One kind of processing found on an input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Processing {
    EchoCancel,
    NoiseSuppression,
    AutoGain,
}

impl Processing {
    pub fn as_str(self) -> &'static str {
        match self {
            Processing::EchoCancel => "echo-cancel",
            Processing::NoiseSuppression => "noise-suppression",
            Processing::AutoGain => "auto-gain",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Processing::EchoCancel => "echo cancelling",
            Processing::NoiseSuppression => "noise suppression",
            Processing::AutoGain => "automatic gain",
        }
    }
}

const NAME_HINTS: &[(&str, Processing)] = &[
    ("echo-cancel", Processing::EchoCancel),
    ("echo_cancel", Processing::EchoCancel),
    ("echocancel", Processing::EchoCancel),
    ("echo cancel", Processing::EchoCancel),
    ("ec_source", Processing::EchoCancel),
    ("webrtc", Processing::EchoCancel),
    ("rnnoise", Processing::NoiseSuppression),
    ("noise_suppress", Processing::NoiseSuppression),
    ("noise-suppress", Processing::NoiseSuppression),
    ("noise suppress", Processing::NoiseSuppression),
    ("noise cancel", Processing::NoiseSuppression),
    ("denoise", Processing::NoiseSuppression),
    ("deepfilter", Processing::NoiseSuppression),
    ("noisetorch", Processing::NoiseSuppression),
    ("agc", Processing::AutoGain),
    ("auto-gain", Processing::AutoGain),
    ("autogain", Processing::AutoGain),
    ("gain_control", Processing::AutoGain),
];

fn truthy(v: &str) -> bool {
    matches!(v.trim_matches('"').to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "on")
}

/// Processing on an input, from its node name, description and properties (empty map when unknown).
pub fn detect(node_name: &str, description: &str, props: &BTreeMap<String, String>) -> Vec<Processing> {
    let mut found = Vec::new();
    let text = format!("{node_name} {description}").to_ascii_lowercase();
    for (hint, p) in NAME_HINTS {
        if text.contains(hint) {
            found.push(*p);
        }
    }
    for (k, v) in props {
        let k = k.to_ascii_lowercase();
        if k.starts_with("aec.") || k.contains("echo_cancel") || k.contains("echo-cancel") {
            found.push(Processing::EchoCancel);
        }
        if (k.contains("noise_suppression") || k.contains("noise-suppression")) && truthy(v) {
            found.push(Processing::NoiseSuppression);
        }
        if (k.contains("gain_control") || k.ends_with(".agc")) && truthy(v) {
            found.push(Processing::AutoGain);
        }
        let v = v.to_ascii_lowercase();
        if (k == "factory.name" || k == "node.group" || k == "media.name") && v.contains("echo-cancel") {
            found.push(Processing::EchoCancel);
        }
    }
    found.sort();
    found.dedup();
    found
}

/// The properties of source `node_name` from `pactl list sources` output.
pub fn parse_pactl_sources(text: &str, node_name: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for block in text.split("\nSource #") {
        let named = block.lines().any(|l| {
            let l = l.trim();
            l == format!("Name: {node_name}") || l == format!("node.name = \"{node_name}\"")
        });
        if !named {
            continue;
        }
        let mut in_props = false;
        for line in block.lines() {
            let t = line.trim();
            if t == "Properties:" {
                in_props = true;
                continue;
            }
            if in_props {
                match t.split_once(" = ") {
                    Some((k, v)) => {
                        out.insert(k.to_string(), v.trim_matches('"').to_string());
                    }
                    None if !t.is_empty() && !line.starts_with("\t\t") => in_props = false,
                    None => {}
                }
            }
        }
    }
    out
}

/// Reads the input's properties with `pactl` (empty when it is not installed or fails).
pub fn source_properties(node_name: &str) -> BTreeMap<String, String> {
    std::process::Command::new("pactl")
        .args(["list", "sources"])
        .env("LC_ALL", "C")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| parse_pactl_sources(&String::from_utf8_lossy(&o.stdout), node_name))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACTL: &str = "Source #55
\tState: SUSPENDED
\tName: alsa_input.pci-0000_00_1f.3.analog-stereo
\tDescription: Built-in Audio Analog Stereo
\tProperties:
\t\talsa.card = \"0\"
\t\tnode.name = \"alsa_input.pci-0000_00_1f.3.analog-stereo\"
\tPorts:
\t\tanalog-input-mic: Microphone
\nSource #71
\tState: RUNNING
\tName: echo-cancel-source
\tDescription: Echo-Cancel Source
\tProperties:
\t\tnode.name = \"echo-cancel-source\"
\t\taec.method = \"webrtc\"
\t\twebrtc.gain_control = \"true\"
\t\twebrtc.noise_suppression = \"false\"
";

    #[test]
    fn echo_cancel_nodes_are_flagged_and_raw_mics_are_not() {
        let raw = "alsa_input.pci-0000_00_1f.3.analog-stereo";
        let p = parse_pactl_sources(PACTL, raw);
        assert_eq!(p.get("alsa.card").map(String::as_str), Some("0"));
        assert!(detect(raw, "Built-in Audio Analog Stereo", &p).is_empty());

        let props = parse_pactl_sources(PACTL, "echo-cancel-source");
        assert_eq!(props.get("aec.method").map(String::as_str), Some("webrtc"));
        assert_eq!(
            detect("echo-cancel-source", "Echo-Cancel Source", &props),
            [Processing::EchoCancel, Processing::AutoGain]
        );
        // From the name alone, without pactl.
        assert_eq!(
            detect("rnnoise_source", "Noise Canceling source", &BTreeMap::new()),
            [Processing::NoiseSuppression]
        );
    }
}
