//! Finds the RAW an export came from by name: "DSC01234_16x9 (2).jpg" belongs to "DSC01234.ARW".
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub type Index = BTreeMap<String, Vec<PathBuf>>;

fn stem(p: &Path) -> String {
    p.file_stem().unwrap_or_default().to_string_lossy().to_lowercase()
}

pub fn build_index(raws: Vec<PathBuf>) -> Index {
    let mut index = Index::new();
    for p in raws {
        index.entry(stem(&p)).or_default().push(p);
    }
    index
}

/// DSC01234 must not match inside DSC012345 or XDSC01234
fn contains_name(name: &str, raw: &str) -> bool {
    name.match_indices(raw).any(|(i, _)| {
        let before = name[..i].chars().next_back();
        let after = name[i + raw.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

pub fn candidates_for(export: &Path, index: &Index) -> Vec<PathBuf> {
    let name = stem(export);
    if let Some(exact) = index.get(&name) {
        return exact.clone();
    }
    let mut best = "";
    for s in index.keys() {
        if s.chars().count() >= 4 && s.len() > best.len() && contains_name(&name, s) {
            best = s;
        }
    }
    index.get(best).cloned().unwrap_or_default()
}
