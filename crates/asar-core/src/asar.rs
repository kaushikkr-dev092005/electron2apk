use crate::AsarError;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AsarEntry {
    pub path: String,
    pub size: u64,
    pub offset: u64,
    pub unpacked: bool,
    pub executable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AsarArchiveInfo {
    pub archive_size: u64,
    pub data_offset: u64,
    pub header_json_len: u32,
    pub entries: Vec<AsarEntry>,
    pub total_payload_bytes: u64,
    pub unpacked_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AsarExtractReport {
    pub files_extracted: usize,
    pub unpacked_copied: usize,
    pub total_bytes: u64,
}

#[derive(Debug)]
struct ParsedHeader {
    data_offset: u64,
    header_json_len: u32,
    root: Value,
}

fn read_u32_le(r: &mut impl Read) -> Result<u32, AsarError> {
    let mut buf = [0u8; 4];
    r.read_exact(&mut buf)?;
    Ok(u32::from_le_bytes(buf))
}

fn parse_asar_header(file: &mut File) -> Result<ParsedHeader, AsarError> {
    let file_len = file.metadata()?.len();
    if file_len < 16 {
        return Err(AsarError::InvalidArchive(
            "File is smaller than 16-byte ASAR Pickle header".into(),
        ));
    }

    file.seek(SeekFrom::Start(0))?;
    let size_pickle_payload = read_u32_le(file)?;
    let header_size = read_u32_le(file)?;
    let _header_payload_size = read_u32_le(file)?;
    let json_len = read_u32_le(file)?;

    if size_pickle_payload != 4 {
        return Err(AsarError::InvalidArchive(format!(
            "Unexpected ASAR size pickle payload: {size_pickle_payload}"
        )));
    }

    let data_offset = 8u64
        .checked_add(u64::from(header_size))
        .ok_or_else(|| AsarError::InvalidArchive("Header size overflow".into()))?;

    if data_offset > file_len || 16u64 + u64::from(json_len) > file_len {
        return Err(AsarError::InvalidArchive(
            "ASAR header extends past end of file".into(),
        ));
    }

    let mut json_bytes = vec![0u8; json_len as usize];
    file.read_exact(&mut json_bytes)?;
    let root: Value = serde_json::from_slice(&json_bytes)?;

    Ok(ParsedHeader {
        data_offset,
        header_json_len: json_len,
        root,
    })
}

fn collect_entries(
    node: &Value,
    prefix: &str,
    out: &mut Vec<AsarEntry>,
) -> Result<(), AsarError> {
    let files_obj = node
        .get("files")
        .and_then(|v| v.as_object())
        .ok_or_else(|| AsarError::InvalidArchive("Missing 'files' object in header".into()))?;

    for (name, val) in files_obj {
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };

        if val.get("files").is_some() {
            collect_entries(val, &rel, out)?;
        } else if val.get("link").is_some() {
            // Skip symbolic link metadata entries in v0.1
            continue;
        } else {
            let size = val
                .get("size")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| AsarError::InvalidArchive(format!("Missing size for {rel}")))?;
            let unpacked = val
                .get("unpacked")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let executable = val
                .get("executable")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let offset = if unpacked {
                0
            } else {
                match val.get("offset") {
                    Some(Value::String(s)) => s.parse::<u64>().map_err(|_| {
                        AsarError::InvalidArchive(format!("Invalid offset string for {rel}: {s}"))
                    })?,
                    Some(Value::Number(n)) => n.as_u64().ok_or_else(|| {
                        AsarError::InvalidArchive(format!("Invalid numeric offset for {rel}"))
                    })?,
                    _ => {
                        return Err(AsarError::InvalidArchive(format!(
                            "Missing offset for packed entry {rel}"
                        )))
                    }
                }
            };

            out.push(AsarEntry {
                path: rel,
                size,
                offset,
                unpacked,
                executable,
            });
        }
    }
    Ok(())
}

/// Inspect an `.asar` archive without extracting file payloads.
pub fn inspect_asar(asar_path: &Path) -> Result<AsarArchiveInfo, AsarError> {
    let mut file = File::open(asar_path)?;
    let archive_size = file.metadata()?.len();
    let parsed = parse_asar_header(&mut file)?;

    let mut entries = Vec::new();
    collect_entries(&parsed.root, "", &mut entries)?;

    let total_payload_bytes = entries.iter().map(|e| e.size).sum();
    let unpacked_count = entries.iter().filter(|e| e.unpacked).count();

    Ok(AsarArchiveInfo {
        archive_size,
        data_offset: parsed.data_offset,
        header_json_len: parsed.header_json_len,
        entries,
        total_payload_bytes,
        unpacked_count,
    })
}

fn safe_join(dest_dir: &Path, rel: &str) -> Result<PathBuf, AsarError> {
    let rel_path = Path::new(rel);
    let mut clean = PathBuf::from(dest_dir);
    for comp in rel_path.components() {
        match comp {
            Component::Normal(p) => clean.push(p),
            Component::CurDir => {}
            _ => {
                return Err(AsarError::InvalidArchive(format!(
                    "Unsafe path component in ASAR entry: {rel}"
                )))
            }
        }
    }
    Ok(clean)
}

/// Extract an `.asar` archive (and optional `<archive>.unpacked` sibling files) into `dest_dir`.
pub fn extract_asar(asar_path: &Path, dest_dir: &Path) -> Result<AsarExtractReport, AsarError> {
    let mut file = File::open(asar_path)?;
    let archive_size = file.metadata()?.len();
    let parsed = parse_asar_header(&mut file)?;

    let mut entries = Vec::new();
    collect_entries(&parsed.root, "", &mut entries)?;

    fs::create_dir_all(dest_dir)?;

    let unpacked_root = PathBuf::from(format!("{}.unpacked", asar_path.display()));
    let mut files_extracted = 0usize;
    let mut unpacked_copied = 0usize;
    let mut total_bytes = 0u64;

    let mut buf = vec![0u8; 64 * 1024];

    for entry in &entries {
        let out_path = safe_join(dest_dir, &entry.path)?;
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }

        if entry.unpacked {
            let src_unpacked = safe_join(&unpacked_root, &entry.path)?;
            if src_unpacked.exists() {
                fs::copy(&src_unpacked, &out_path)?;
                unpacked_copied += 1;
                total_bytes += entry.size;
            }
            continue;
        }

        let start = parsed
            .data_offset
            .checked_add(entry.offset)
            .ok_or_else(|| AsarError::InvalidArchive("Entry offset overflow".into()))?;
        let end = start
            .checked_add(entry.size)
            .ok_or_else(|| AsarError::InvalidArchive("Entry end overflow".into()))?;
        if end > archive_size {
            return Err(AsarError::InvalidArchive(format!(
                "Entry {} extends past archive EOF ({end} > {archive_size})",
                entry.path
            )));
        }

        file.seek(SeekFrom::Start(start))?;
        let mut out_file = File::create(&out_path)?;
        let mut remaining = entry.size;
        while remaining > 0 {
            let to_read = remaining.min(buf.len() as u64) as usize;
            file.read_exact(&mut buf[..to_read])?;
            out_file.write_all(&buf[..to_read])?;
            remaining -= to_read as u64;
        }

        #[cfg(unix)]
        if entry.executable {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = out_file.metadata()?.permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&out_path, perms)?;
        }

        files_extracted += 1;
        total_bytes += entry.size;
    }

    Ok(AsarExtractReport {
        files_extracted,
        unpacked_copied,
        total_bytes,
    })
}

enum TreeNode {
    Dir(BTreeMap<String, TreeNode>),
    File {
        src_path: PathBuf,
        size: u64,
        executable: bool,
    },
}

fn insert_node(root: &mut BTreeMap<String, TreeNode>, parts: &[&str], leaf: TreeNode) {
    if parts.len() == 1 {
        root.insert(parts[0].to_string(), leaf);
        return;
    }
    let dir = root
        .entry(parts[0].to_string())
        .or_insert_with(|| TreeNode::Dir(BTreeMap::new()));
    if let TreeNode::Dir(children) = dir {
        insert_node(children, &parts[1..], leaf);
    }
}

fn build_header_json(
    children: &BTreeMap<String, TreeNode>,
    offset_cursor: &mut u64,
    data_files: &mut Vec<PathBuf>,
) -> Value {
    let mut map = Map::new();
    for (name, node) in children {
        match node {
            TreeNode::Dir(sub) => {
                let mut dir_obj = Map::new();
                dir_obj.insert(
                    "files".into(),
                    build_header_json(sub, offset_cursor, data_files),
                );
                map.insert(name.clone(), Value::Object(dir_obj));
            }
            TreeNode::File {
                src_path,
                size,
                executable,
            } => {
                let mut f_obj = Map::new();
                f_obj.insert("size".into(), Value::from(*size));
                f_obj.insert("offset".into(), Value::String(offset_cursor.to_string()));
                if *executable {
                    f_obj.insert("executable".into(), Value::Bool(true));
                }
                *offset_cursor += *size;
                data_files.push(src_path.clone());
                map.insert(name.clone(), Value::Object(f_obj));
            }
        }
    }
    Value::Object(map)
}

/// Pack a directory into a valid Chromium Pickle `.asar` archive.
pub fn pack_asar(src_dir: &Path, out_asar: &Path) -> Result<AsarArchiveInfo, AsarError> {
    if !src_dir.is_dir() {
        return Err(AsarError::UnsupportedInput(format!(
            "{} is not a directory",
            src_dir.display()
        )));
    }

    let mut tree: BTreeMap<String, TreeNode> = BTreeMap::new();
    for entry in WalkDir::new(src_dir).sort_by_file_name() {
        let entry = entry.map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        let path = entry.path();
        if path == src_dir {
            continue;
        }
        let rel = path
            .strip_prefix(src_dir)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;

        let parts: Vec<String> = rel
            .components()
            .filter_map(|c| match c {
                Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect();
        if parts.is_empty() {
            continue;
        }
        // Skip hidden VCS/OS metadata directories such as .git or .DS_Store
        if parts.iter().any(|p| p == ".git" || p == ".DS_Store") {
            continue;
        }

        if entry.file_type().is_file() {
            let meta = entry.metadata().map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
            #[cfg(unix)]
            let executable = {
                use std::os::unix::fs::PermissionsExt;
                meta.permissions().mode() & 0o111 != 0
            };
            #[cfg(not(unix))]
            let executable = false;

            let part_refs: Vec<&str> = parts.iter().map(String::as_str).collect();
            insert_node(
                &mut tree,
                &part_refs,
                TreeNode::File {
                    src_path: path.to_path_buf(),
                    size: meta.len(),
                    executable,
                },
            );
        }
    }

    let mut offset_cursor = 0u64;
    let mut data_files = Vec::new();
    let files_val = build_header_json(&tree, &mut offset_cursor, &mut data_files);
    let mut root_obj = Map::new();
    root_obj.insert("files".into(), files_val);
    let header_json = serde_json::to_string(&Value::Object(root_obj))?;
    let json_bytes = header_json.as_bytes();
    let json_len = json_bytes.len() as u32;
    let aligned_len = (json_len + 3) & !3;
    let pad = (aligned_len - json_len) as usize;

    let header_payload_size = 4u32 + aligned_len;
    let header_pickle_total = 4u32 + header_payload_size;

    if let Some(parent) = out_asar.parent() {
        fs::create_dir_all(parent)?;
    }

    let mut out = File::create(out_asar)?;
    out.write_all(&4u32.to_le_bytes())?;
    out.write_all(&header_pickle_total.to_le_bytes())?;
    out.write_all(&header_payload_size.to_le_bytes())?;
    out.write_all(&json_len.to_le_bytes())?;
    out.write_all(json_bytes)?;
    if pad > 0 {
        out.write_all(&vec![0u8; pad])?;
    }

    for src in &data_files {
        let mut f = File::open(src)?;
        std::io::copy(&mut f, &mut out)?;
    }
    out.flush()?;

    inspect_asar(out_asar)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn pack_inspect_extract_roundtrip() {
        let src = tempdir().unwrap();
        let nested = src.path().join("renderer");
        fs::create_dir_all(&nested).unwrap();
        fs::write(
            src.path().join("package.json"),
            r#"{"name":"demo","main":"main.js"}"#,
        )
        .unwrap();
        fs::write(src.path().join("main.js"), "console.log('hi');").unwrap();
        fs::write(nested.join("index.html"), "<h1>Hello</h1>").unwrap();

        let out_dir = tempdir().unwrap();
        let asar_path = out_dir.path().join("app.asar");
        let info = pack_asar(src.path(), &asar_path).unwrap();
        assert_eq!(info.entries.len(), 3);

        let inspected = inspect_asar(&asar_path).unwrap();
        assert_eq!(inspected.entries.len(), 3);

        let extract_dir = out_dir.path().join("extracted");
        let report = extract_asar(&asar_path, &extract_dir).unwrap();
        assert_eq!(report.files_extracted, 3);
        assert_eq!(
            fs::read_to_string(extract_dir.join("renderer/index.html")).unwrap(),
            "<h1>Hello</h1>"
        );
        assert_eq!(
            fs::read_to_string(extract_dir.join("main.js")).unwrap(),
            "console.log('hi');"
        );
    }
}
