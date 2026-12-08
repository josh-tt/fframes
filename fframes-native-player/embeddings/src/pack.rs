//! A revision-pinned, optional model pack, installed entirely under player preferences.
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

use crate::Result;
pub const REVISION: &str = "59c01294eefe1dec2978aebbd6494c7eb1def888";
pub const TOTAL_BYTES: u64 = 625_238_267;
const FILES: &[(&str, u64, &str)] = &[
    (
        "audio.onnx",
        121_656_576,
        "0b6020abe8b5d2d5857c63c417b6d9f176c5a28cfc9d362006d5fba86b7f1496",
    ),
    (
        "text.onnx",
        501_461_325,
        "4a9109870ef9d8c059726596b866dfa896f80b2bb42b0dbecd60943632a55af0",
    ),
    (
        "tokenizer.json",
        2_108_746,
        "77ef92283d67f0d97e1454909a964afcbfa2019f0fb9f18f8e88d5c25c3ba729",
    ),
    (
        "clap.json",
        262,
        "0078c87d0fdf3185cdb771733f51f7e4ceed51385eca754d133c9d303dcf50fe",
    ),
    (
        "LICENSE",
        11358,
        "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30",
    ),
];

pub fn location(prefs: &Path) -> PathBuf {
    prefs.join("semantic-models").join(REVISION)
}

fn copy_checked(
    mut input: impl Read,
    mut output: impl Write,
    size: u64,
    digest: &str,
    mut progress: impl FnMut(u64) -> Result<()>,
) -> Result<()> {
    let mut hash = Sha256::new();
    let mut count = 0;
    let mut buf = vec![0; 128 * 1024];
    loop {
        progress(count)?;
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        count += n as u64;
        if count > size {
            return Err("Model file exceeded expected size".into());
        }
        output.write_all(&buf[..n])?;
        hash.update(&buf[..n]);
    }
    if count != size || format!("{:x}", hash.finalize()) != digest {
        return Err("Model file checksum mismatch".into());
    }
    Ok(())
}

pub fn installed(prefs: &Path) -> bool {
    let dir = location(prefs);
    FILES.iter().all(|(name, size, _)| {
        fs::metadata(dir.join(name)).is_ok_and(|m| m.is_file() && m.len() == *size)
    })
}

pub fn install(prefs: &Path, mut progress: impl FnMut(u64) -> Result<()>) -> Result<()> {
    let dest = location(prefs);
    let parent = dest.parent().unwrap();
    fs::create_dir_all(parent)?;
    let lock = fs::File::create(parent.join("installation.lock"))?;
    lock.try_lock()?;
    let backup = parent.join(format!("{REVISION}.previous"));
    if backup.exists() && !dest.exists() {
        fs::rename(&backup, &dest)?;
    }
    let temp = tempfile::tempdir_in(parent)?;
    let mut done = 0;
    for &(name, size, hash) in FILES {
        let target = temp.path().join(name);
        let mut update = |n| progress(done + n);
        if let Ok(existing) = fs::File::open(dest.join(name)) {
            update(0)?;
            if copy_checked(existing, std::io::sink(), size, hash, &mut update).is_ok() {
                fs::hard_link(dest.join(name), &target)?;
                done += size;
                continue;
            }
        }
        update(0)?;
        let url = format!(
            "https://huggingface.co/codebucketsolutions/clap-htsat-unfused-onnx/resolve/{REVISION}/{name}"
        );
        let response = ureq::get(&url).call()?;
        let mut file = fs::File::create(target)?;
        copy_checked(
            response.into_body().into_reader(),
            &mut file,
            size,
            hash,
            update,
        )?;
        file.sync_all()?;
        done += size;
    }
    progress(done)?;
    // Preserve the last usable pack if activating the replacement fails.
    if dest.exists() {
        if backup.exists() {
            fs::remove_dir_all(&backup)?;
        }
        fs::rename(&dest, &backup)?;
    }
    if let Err(e) = fs::rename(temp.path(), &dest) {
        if backup.exists() && !dest.exists() {
            fs::rename(&backup, &dest)?;
        }
        return Err(e.into());
    }
    if backup.exists() {
        fs::remove_dir_all(backup)?;
    }
    Ok(())
}

pub fn remove(prefs: &Path) -> Result<()> {
    let dest = location(prefs);
    if !dest.exists() {
        return Ok(());
    }
    let lock = fs::File::create(dest.parent().unwrap().join("installation.lock"))?;
    lock.try_lock()?;
    fs::remove_dir_all(dest)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checksum_and_cancellation() {
        assert_eq!(FILES.iter().map(|f| f.1).sum::<u64>(), TOTAL_BYTES);
        assert!(copy_checked(&b"abc"[..], Vec::new(), 3, "wrong", |_| Ok(())).is_err());
        assert!(
            copy_checked(&b"abc"[..], Vec::new(), 3, "wrong", |_| Err(
                "Cancelled".into()
            ))
            .unwrap_err()
            .to_string()
            .contains("Cancelled")
        );
    }
}
