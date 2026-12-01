use std::process::Command;

use serde_json::Value;

/// Query the active physical modes, including when Spotlit is running tray-only.
pub(super) fn needs_uhd() -> Option<bool> {
    let output = Command::new("busctl")
        .args([
            "--user",
            "--auto-start=no",
            "--timeout=2s",
            "--json=short",
            "call",
            "org.gnome.Mutter.DisplayConfig",
            "/org/gnome/Mutter/DisplayConfig",
            "org.gnome.Mutter.DisplayConfig",
            "GetCurrentState",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    active_modes_need_uhd(&serde_json::from_slice(&output.stdout).ok()?)
}

fn active_modes_need_uhd(state: &Value) -> Option<bool> {
    // Mutter's monitor tuple contains all supported modes; only is-current is active.
    let mut active = state["data"][1]
        .as_array()?
        .iter()
        .filter_map(|monitor| monitor[1].as_array())
        .flatten()
        .filter(|mode| mode[6]["is-current"]["data"].as_bool() == Some(true))
        .filter_map(|mode| Some((mode[1].as_u64()?, mode[2].as_u64()?)))
        .filter(|&(w, h)| w > 0 && h > 0)
        .peekable();
    active.peek()?;
    Some(active.any(|(w, h)| w.max(h) > 1920 || w.min(h) > 1080))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_active_physical_modes_determine_quality() {
        let hd = json!(["hd", 1920, 1080, 60, 1, [1], {"is-current":{"data":true}}]);
        let uhd = json!(["uhd", 3840, 2160, 60, 1.5, [1.5], {"is-current":{"data":true}}]);
        let inactive = json!(["uhd", 3840, 2160, 60, 1, [1], {}]);
        let state =
            |modes: Value| json!({"data":[1, [[[], [hd, inactive], {}], [[], modes, {}]], [], {}]});
        assert_eq!(active_modes_need_uhd(&state(json!([]))), Some(false));
        assert_eq!(active_modes_need_uhd(&state(json!([uhd]))), Some(true));
        assert_eq!(active_modes_need_uhd(&json!({"data":[1,[]]})), None);
    }
}
