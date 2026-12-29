//! The data folder: the database and the key that encrypts saved credentials.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use super::Error;

pub struct DataFolder {
    pub database: PathBuf,
    /// Base64, as `GATEOS_ENCRYPTION_KEY` would hold it.
    pub key: String,
}

/// Creates the folder, the key and an empty database file when they are missing.
/// Everything it creates can be read by this user only.
pub fn prepare(folder: &Path) -> Result<DataFolder, Error> {
    let io = |path: &Path| {
        let path = path.to_path_buf();
        move |e| Error::Io(path, e)
    };
    if !folder.exists() {
        let mut builder = DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(folder).map_err(io(folder))?;
    }

    let database = folder.join("gateos.db");
    let key_file = folder.join("encryption.key");
    let key = match fs::read_to_string(&key_file) {
        Ok(key) => key.trim().to_string(),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if database.exists() {
                return Err(Error::KeyMissing {
                    key: key_file,
                    database,
                });
            }
            let mut bytes = [0u8; 32];
            rand::RngCore::fill_bytes(&mut rand::rng(), &mut bytes);
            let key = STANDARD.encode(bytes);
            create(&key_file)
                .and_then(|mut file| {
                    file.write_all(key.as_bytes())?;
                    file.sync_all()
                })
                .map_err(io(&key_file))?;
            key
        }
        Err(e) => return Err(io(&key_file)(e)),
    };
    crate::platform::crypto::CryptoKeys::parse(&key, "local")
        .map_err(|e| Error::KeyInvalid(key_file.clone(), e.to_string()))?;

    // Made here and not by SQLite, which would let others read it. The files
    // SQLite adds beside it take their permissions from it.
    if !database.exists() {
        create(&database).map_err(io(&database))?;
    }
    Ok(DataFolder { database, key })
}

fn create(path: &Path) -> std::io::Result<fs::File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}
