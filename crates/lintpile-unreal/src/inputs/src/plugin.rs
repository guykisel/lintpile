use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Debug, Deserialize)]
struct UnrealPluginDescriptor {
    #[serde(default, rename = "Plugins")]
    plugins: Vec<UnrealPluginRef>,
}

#[derive(Debug, Deserialize)]
struct UnrealPluginRef {
    #[serde(rename = "Name")]
    name: String,
    #[serde(default = "default_true", rename = "Enabled")]
    enabled: bool,
}

fn default_true() -> bool {
    true
}

pub fn dependencies(text: &str) -> Option<BTreeSet<String>> {
    let parsed: UnrealPluginDescriptor =
        serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text)).ok()?;
    Some(
        parsed
            .plugins
            .into_iter()
            .filter(|p| p.enabled)
            .map(|p| p.name)
            .collect(),
    )
}
