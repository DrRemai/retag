//! Presets and settings, kept as readable JSON.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fs, io, time};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub group: String,
    pub fields: BTreeMap<String, String>,
}

pub struct Store {
    dir: PathBuf,
}
impl Store {
    pub fn new(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        Ok(Self { dir: dir.into() })
    }
    pub fn dir(&self) -> &Path {
        &self.dir
    }
    fn load<T: serde::de::DeserializeOwned>(&self, name: &str) -> Option<T> {
        let file = self.dir.join(name);
        let text = fs::read(&file).ok()?;
        serde_json::from_slice(&text)
            .map_err(|_| {
                // Kept for rescue instead of being overwritten
                let now = time::SystemTime::now().duration_since(time::UNIX_EPOCH).unwrap_or_default().as_millis();
                let _ = fs::rename(&file, self.dir.join(format!("{name}.damaged-{now}")));
            })
            .ok()
    }
    fn save(&self, name: &str, value: &impl Serialize) -> io::Result<()> {
        let tmp = self.dir.join(format!("{name}.tmp"));
        fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
        fs::rename(tmp, self.dir.join(name))
    }
    pub fn presets(&self) -> Vec<Preset> {
        self.load("presets.json").unwrap_or_else(|| {
            let fields = [("make", "SONY"), ("model", "ILCE-7M3")].map(|(k, v)| (k.to_string(), v.to_string())).into();
            vec![Preset { id: "sony-a7iii".into(), name: "Sony A7 III".into(), group: "camera".into(), fields }]
        })
    }
    pub fn save_presets(&self, presets: &[Preset]) -> io::Result<()> {
        self.save("presets.json", &presets)
    }
    pub fn settings(&self) -> Map<String, Value> {
        self.load("settings.json").unwrap_or_default()
    }
    pub fn save_settings(&self, settings: &Map<String, Value>) -> io::Result<()> {
        self.save("settings.json", settings)
    }
}
