use crate::art::SCENES;
use rand::{RngCore, rngs::OsRng};
use std::{
    fs,
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use toml_edit::{DocumentMut, value};

pub fn path() -> Option<PathBuf> {
    std::env::home_dir().map(|home| home.join(".sparse/config.toml"))
}

fn document(path: &Path) -> io::Result<DocumentMut> {
    match fs::read_to_string(path) {
        Ok(s) => s
            .parse()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(DocumentMut::new()),
        Err(e) => Err(e),
    }
}

fn slug(index: usize) -> String {
    SCENES[index].0.replace(' ', "-")
}

pub fn load(path: &Path) -> io::Result<Option<usize>> {
    let doc = document(path)?;
    let Some(name) = doc.get("background").and_then(|v| v.as_str()) else {
        return Ok(None);
    };
    Ok((0..SCENES.len()).find(|&i| slug(i) == name))
}

pub fn save(path: &Path, index: usize) -> io::Result<()> {
    // Re-read to preserve unrelated settings edited while Sparse was open.
    let mut doc = document(path)?;
    let mut next = value(slug(index));
    if let Some(old) = doc.get("background").and_then(|v| v.as_value()) {
        *next.as_value_mut().unwrap().decor_mut() = old.decor().clone();
    }
    doc["background"] = next;
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("Ruta de configuración inválida"))?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let temp = dir.join(format!(".config-{:016x}.tmp", OsRng.next_u64()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)?;
    let result = (|| {
        file.write_all(doc.to_string().as_bytes())?;
        file.sync_all()?;
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remembers_by_name_and_preserves_other_settings() {
        let dir = std::env::temp_dir().join(format!("sparse-test-{}", std::process::id()));
        let path = dir.join("config.toml");
        assert_eq!(load(&path).unwrap(), None);
        save(&path, 2).unwrap();
        assert_eq!(load(&path).unwrap(), Some(2));
        fs::write(
            &path,
            "background = 'missing' # escena\n[other]\nzoom = 3\n",
        )
        .unwrap();
        assert_eq!(load(&path).unwrap(), None);
        save(&path, 0).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("alpine-dawn") && text.contains("# escena") && text.contains("zoom = 3")
        );
        fs::write(&path, "invalid = [").unwrap();
        assert!(save(&path, 1).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "invalid = [");
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
