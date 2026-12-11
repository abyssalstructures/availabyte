use std::collections::{HashMap, VecDeque};
use std::ffi::OsStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use anyhow::Context;
use availabyte_core::{DiskTree, NodeFlags, NodeId};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_OFFLINE,
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM, FILE_BEGIN,
    FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    ReadFile, SetFilePointerEx,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{FSCTL_GET_NTFS_VOLUME_DATA, NTFS_VOLUME_DATA_BUFFER};

use crate::windows::volumes::to_wide_null;
use crate::windows::walker::filetime_to_unix_secs;
use crate::{ScanProgress, ScanRequest, ScanStage};

const MFT_ROOT_RECORD: u64 = 5;
const FIRST_USER_RECORD: u64 = 16;
const USA_STRIDE: usize = 512;

struct RawHandle(HANDLE);
impl Drop for RawHandle {
    fn drop(&mut self) {
        if self.0 != INVALID_HANDLE_VALUE && !self.0.is_null() {
            unsafe { CloseHandle(self.0) };
        }
    }
}

#[derive(Clone)]
struct ParsedLink {
    parent_ref: u64,
    name: String,
    namespace: u8,
}

struct ParsedRecord {
    is_dir: bool,
    mtime_secs: i64,
    flags: NodeFlags,
    logical_size: u64,
    allocated_size: u64,
}

pub fn scan_ntfs_mft(
    drive_letter: char,
    req: &ScanRequest,
    progress: &Arc<ScanProgress>,
    cancel: &Arc<AtomicBool>,
) -> anyhow::Result<DiskTree> {
    let start = Instant::now();
    progress.set_stage(ScanStage::ReadingMft);

    let volume_path = format!(r"\\.\{}:", drive_letter);
    let volume_w = to_wide_null(OsStr::new(&volume_path));
    let handle = unsafe {
        CreateFileW(
            volume_w.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            0 as FILE_FLAGS_AND_ATTRIBUTES,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        anyhow::bail!("Cannot open raw volume {volume_path}");
    }
    let handle = RawHandle(handle);

    let mut vol_data: NTFS_VOLUME_DATA_BUFFER = unsafe { std::mem::zeroed() };
    let mut bytes_ret = 0u32;
    let ioctl_ok = unsafe {
        DeviceIoControl(
            handle.0,
            FSCTL_GET_NTFS_VOLUME_DATA,
            std::ptr::null(),
            0,
            (&mut vol_data as *mut NTFS_VOLUME_DATA_BUFFER).cast(),
            std::mem::size_of::<NTFS_VOLUME_DATA_BUFFER>() as u32,
            &mut bytes_ret,
            std::ptr::null_mut(),
        ) != 0
    };
    if !ioctl_ok {
        anyhow::bail!("FSCTL_GET_NTFS_VOLUME_DATA failed for {volume_path}");
    }

    let sector_size = vol_data.BytesPerSector as usize;
    let cluster_size = vol_data.BytesPerCluster as usize;
    let record_size = vol_data.BytesPerFileRecordSegment as usize;
    if sector_size < USA_STRIDE
        || cluster_size < sector_size
        || !(USA_STRIDE..=65_536).contains(&record_size)
        || !record_size.is_multiple_of(USA_STRIDE)
        || vol_data.MftStartLcn <= 0
        || vol_data.TotalClusters <= 0
        || vol_data.MftValidDataLength <= 0
    {
        anyhow::bail!("Unsupported NTFS geometry");
    }

    // Read MFT Record #0 to discover all non-resident $MFT data runs.
    let rec0_read_len = align_up(record_size, sector_size);
    let mut rec0_buf = vec![0u8; rec0_read_len];
    let mft_start_offset = vol_data.MftStartLcn.saturating_mul(cluster_size as i64);
    read_exact_at(handle.0, mft_start_offset, &mut rec0_buf)
        .context("Failed to read MFT record #0")?;
    apply_usa_fixup(&mut rec0_buf[..record_size]).context("Invalid MFT record #0 USA fixup")?;

    let (mft_runs, has_attr_list) = extract_mft_data_runs(&rec0_buf[..record_size])
        .context("Could not locate $MFT $DATA runs")?;

    let max_mft_bytes = vol_data.MftValidDataLength as u64;
    let total_clusters = vol_data.TotalClusters as u64;
    let mut total_run_bytes: u64 = 0;
    for &(lcn, clusters) in &mft_runs {
        if lcn >= 0
            && (lcn as u64)
                .checked_add(clusters)
                .is_none_or(|end| end > total_clusters)
        {
            anyhow::bail!("$MFT run exceeds volume cluster bounds");
        }
        let run_b = clusters
            .checked_mul(cluster_size as u64)
            .context("$MFT run byte size overflow")?;
        total_run_bytes = total_run_bytes.saturating_add(run_b);
    }
    if total_run_bytes < max_mft_bytes {
        anyhow::bail!(
            "$MFT runlist covers {total_run_bytes} bytes (< MftValidDataLength {max_mft_bytes}; attr_list={has_attr_list})"
        );
    }

    let estimated_records = (max_mft_bytes / (record_size as u64)).min(10_000_000) as usize;

    let mut records: HashMap<u64, ParsedRecord> = HashMap::with_capacity(estimated_records / 2);
    let mut ext_sizes: HashMap<u64, (u64, u64)> = HashMap::new();
    let mut dir_children: HashMap<u64, Vec<(u64, String, bool)>> = HashMap::new();

    // Chunk size must be a clean multiple of cluster_size, sector_size, and record_size.
    let step = lcm(cluster_size, record_size).max(sector_size);
    let target_chunk = 2 * 1024 * 1024;
    let chunk_size = (target_chunk / step).max(1) * step;
    let mut io_buf = vec![0u8; chunk_size];

    let mut global_mft_bytes: u64 = 0;
    let mut files_seen = 0u64;
    let mut dirs_seen = 0u64;

    for (lcn, clusters) in mft_runs {
        if cancel.load(Ordering::Relaxed) {
            anyhow::bail!("Scan cancelled");
        }
        if global_mft_bytes >= max_mft_bytes {
            break;
        }
        if lcn < 0 {
            // Sparse MFT run: advance virtual record index without reading disk.
            let skip_bytes = clusters.saturating_mul(cluster_size as u64);
            global_mft_bytes = global_mft_bytes.saturating_add(skip_bytes);
            continue;
        }

        let run_bytes = clusters.saturating_mul(cluster_size as u64);
        let run_bytes_capped = run_bytes.min(max_mft_bytes.saturating_sub(global_mft_bytes));
        let mut run_offset: u64 = 0;

        while run_offset < run_bytes_capped {
            if cancel.load(Ordering::Relaxed) {
                anyhow::bail!("Scan cancelled");
            }
            let remaining = (run_bytes_capped - run_offset) as usize;
            let raw_to_read = remaining.min(chunk_size);
            let to_read = align_up(raw_to_read, sector_size).min(chunk_size);

            let disk_offset = (lcn as u64)
                .saturating_mul(cluster_size as u64)
                .saturating_add(run_offset) as i64;
            let read_len = read_at(handle.0, disk_offset, &mut io_buf[..to_read])?;
            if read_len == 0 {
                anyhow::bail!("Unexpected EOF reading $MFT at byte offset {disk_offset}");
            }

            let usable_len = read_len.min(raw_to_read);
            let full_records = usable_len / record_size;

            for r_idx in 0..full_records {
                let rec_id = (global_mft_bytes / record_size as u64) + r_idx as u64;
                if rec_id != MFT_ROOT_RECORD && rec_id < FIRST_USER_RECORD {
                    continue;
                }

                let start_off = r_idx * record_size;
                let rec = &mut io_buf[start_off..start_off + record_size];
                if &rec[0..4] != b"FILE" {
                    continue;
                }
                let rec_flags = u16::from_le_bytes([rec[22], rec[23]]);
                if (rec_flags & 0x01) == 0 {
                    continue;
                }
                if apply_usa_fixup(rec).is_err() {
                    continue;
                }

                let base_ref =
                    u64::from_le_bytes(rec[32..40].try_into().unwrap()) & 0x0000_FFFF_FFFF_FFFF;
                if base_ref != 0 {
                    // Extension record: accumulate unnamed $DATA sizes into the base record.
                    let (ext_logical, ext_alloc) = parse_extension_data_sizes(rec);
                    if ext_logical > 0 || ext_alloc > 0 {
                        let entry = ext_sizes.entry(base_ref).or_insert((0, 0));
                        entry.0 = entry.0.saturating_add(ext_logical);
                        entry.1 = entry.1.saturating_add(ext_alloc);
                    }
                    continue;
                }

                if let Some((parsed, links)) = parse_base_record(rec, (rec_flags & 0x02) != 0) {
                    if parsed.is_dir {
                        dirs_seen += 1;
                    } else {
                        files_seen += 1;
                    }
                    if rec_id != MFT_ROOT_RECORD {
                        for (link_idx, link) in links.into_iter().enumerate() {
                            if link.parent_ref == rec_id {
                                continue;
                            }
                            dir_children
                                .entry(link.parent_ref)
                                .or_default()
                                .push((rec_id, link.name, link_idx > 0));
                        }
                    }
                    records.insert(rec_id, parsed);
                }
            }

            let advanced = full_records * record_size;
            if advanced == 0 {
                break;
            }
            run_offset = run_offset.saturating_add(advanced as u64);
            global_mft_bytes = global_mft_bytes.saturating_add(advanced as u64);

            progress.files_scanned.store(files_seen, Ordering::Relaxed);
            progress.dirs_scanned.store(dirs_seen, Ordering::Relaxed);
        }
    }

    progress.set_stage(ScanStage::Finalizing);
    let mut tree = DiskTree::new_with_root(req.path.clone());
    tree.volume_total_bytes = req.volume_total_bytes;
    tree.volume_used_bytes = req.volume_used_bytes;
    tree.scan_mode_label = "MFT Fast Scan".to_string();
    tree.reserve_hint(records.len().min(4_000_000));

    // Breadth-first build starting at MFT Root (#5) so every parent NodeId exists before children.
    let mut queue: VecDeque<(u64, NodeId)> = VecDeque::new();
    queue.push_back((MFT_ROOT_RECORD, NodeId::ROOT));

    let mut total_bytes = 0u64;
    while let Some((mft_parent, tree_parent)) = queue.pop_front() {
        if cancel.load(Ordering::Relaxed) {
            anyhow::bail!("Scan cancelled");
        }
        let Some(children) = dir_children.remove(&mft_parent) else {
            continue;
        };

        for (child_mft, name, is_extra_hardlink) in children {
            let Some(rec) = records.get(&child_mft) else {
                continue;
            };
            let (ext_l, ext_a) = ext_sizes.get(&child_mft).copied().unwrap_or((0, 0));
            let logical = rec.logical_size.saturating_add(ext_l);
            let mut flags = rec.flags;

            let allocated = if rec.is_dir || flags.contains(NodeFlags::IS_CLOUD_ONLY) {
                0
            } else if is_extra_hardlink {
                flags.insert(NodeFlags::IS_HARDLINK_DEDUPED);
                0
            } else {
                rec.allocated_size.saturating_add(ext_a)
            };

            total_bytes = total_bytes.saturating_add(allocated);
            let child_node =
                tree.add_child(tree_parent, &name, logical, allocated, rec.mtime_secs, flags);
            if rec.is_dir {
                queue.push_back((child_mft, child_node));
            }
        }
    }

    progress.bytes_scanned.store(total_bytes, Ordering::Relaxed);
    tree.finalize();
    tree.scan_duration_ms = start.elapsed().as_millis() as u64;
    progress.set_stage(ScanStage::Done);
    Ok(tree)
}

fn record_used_slice(rec: &[u8]) -> Option<(usize, &[u8])> {
    if rec.len() < 42 {
        return None;
    }
    let first_attr = u16::from_le_bytes([rec[20], rec[21]]) as usize;
    let bytes_in_use = u32::from_le_bytes(rec.get(24..28)?.try_into().ok()?) as usize;
    if first_attr < 42 || bytes_in_use > rec.len() || first_attr >= bytes_in_use {
        return None;
    }
    Some((first_attr, &rec[..bytes_in_use]))
}

fn parse_base_record(rec: &[u8], is_dir: bool) -> Option<(ParsedRecord, Vec<ParsedLink>)> {
    let (mut off, bounded) = record_used_slice(rec)?;

    let mut mtime_secs = 0i64;
    let mut dos_attrs = 0u32;
    let mut links: Vec<ParsedLink> = Vec::new();
    let mut logical_size = 0u64;
    let mut allocated_size = 0u64;

    while off.checked_add(16).is_some_and(|end| end <= bounded.len()) {
        let attr_type = u32::from_le_bytes(bounded[off..off + 4].try_into().ok()?);
        if attr_type == 0xFFFF_FFFF {
            break;
        }
        let attr_len = u32::from_le_bytes(bounded[off + 4..off + 8].try_into().ok()?) as usize;
        let Some(attr_end) = off.checked_add(attr_len) else {
            break;
        };
        if attr_len < 16 || attr_end > bounded.len() {
            break;
        }
        let attr = &bounded[off..attr_end];
        let non_resident = attr[8];
        let name_len = attr[9];

        match attr_type {
            // $STANDARD_INFORMATION
            0x10 if non_resident == 0 && attr.len() >= 24 => {
                let val_off = u16::from_le_bytes([attr[20], attr[21]]) as usize;
                let val_len = u32::from_le_bytes([attr[16], attr[17], attr[18], attr[19]]) as usize;
                if val_off
                    .checked_add(val_len)
                    .is_some_and(|end| end <= attr.len())
                    && val_len >= 36
                {
                    let payload = &attr[val_off..val_off + val_len];
                    let mtime_raw = u64::from_le_bytes(payload[8..16].try_into().ok()?);
                    mtime_secs = filetime_to_unix_secs(FILETIME {
                        dwLowDateTime: mtime_raw as u32,
                        dwHighDateTime: (mtime_raw >> 32) as u32,
                    });
                    dos_attrs = u32::from_le_bytes(payload[32..36].try_into().ok()?);
                }
            }
            // $FILE_NAME
            0x30 if non_resident == 0 && attr.len() >= 24 => {
                let val_off = u16::from_le_bytes([attr[20], attr[21]]) as usize;
                let val_len = u32::from_le_bytes([attr[16], attr[17], attr[18], attr[19]]) as usize;
                if val_off
                    .checked_add(val_len)
                    .is_some_and(|end| end <= attr.len())
                    && val_len >= 66
                {
                    let payload = &attr[val_off..val_off + val_len];
                    let parent_ref =
                        u64::from_le_bytes(payload[0..8].try_into().ok()?) & 0x0000_FFFF_FFFF_FFFF;
                    let name_chars = payload[64] as usize;
                    let namespace = payload[65];
                    let utf16_bytes = name_chars * 2;
                    if 66usize
                        .checked_add(utf16_bytes)
                        .is_some_and(|end| end <= payload.len())
                    {
                        let units: Vec<u16> = payload[66..66 + utf16_bytes]
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|c| u16::from_le_bytes(*c))
                            .collect();
                        let name = String::from_utf16_lossy(&units);
                        if !name.is_empty() && name != "." {
                            links.push(ParsedLink {
                                parent_ref,
                                name,
                                namespace,
                            });
                        }
                    }
                }
            }
            // Unnamed $DATA
            0x80 if name_len == 0 => {
                let (l, a) = parse_data_attr_sizes(attr);
                logical_size = logical_size.saturating_add(l);
                allocated_size = allocated_size.saturating_add(a);
            }
            _ => {}
        }

        off = attr_end;
    }

    if links.is_empty() {
        return None;
    }

    // Deduplicate Win32 + DOS 8.3 short name pairs on the same parent directory:
    // Prefer Win32/POSIX/Win32&DOS (namespace != 2) over DOS-only (namespace == 2).
    let has_long_for_parent = |parent: u64| -> bool {
        links
            .iter()
            .any(|other| other.namespace != 2 && other.parent_ref == parent)
    };
    let mut filtered_links: Vec<ParsedLink> = Vec::with_capacity(links.len());
    for link in &links {
        if link.namespace == 2 && has_long_for_parent(link.parent_ref) {
            continue;
        }
        filtered_links.push(link.clone());
    }
    if filtered_links.is_empty() {
        filtered_links = links;
    }

    let mut flags = NodeFlags::NONE;
    if is_dir {
        flags.insert(NodeFlags::IS_DIR);
    }
    if (dos_attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        flags.insert(NodeFlags::IS_REPARSE);
    }
    if (dos_attrs & FILE_ATTRIBUTE_COMPRESSED) != 0 {
        flags.insert(NodeFlags::IS_COMPRESSED);
    }
    if (dos_attrs & FILE_ATTRIBUTE_HIDDEN) != 0 {
        flags.insert(NodeFlags::IS_HIDDEN);
    }
    if (dos_attrs & FILE_ATTRIBUTE_SYSTEM) != 0 {
        flags.insert(NodeFlags::IS_SYSTEM);
    }
    if (dos_attrs
        & (FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
            | FILE_ATTRIBUTE_RECALL_ON_OPEN
            | FILE_ATTRIBUTE_OFFLINE))
        != 0
    {
        flags.insert(NodeFlags::IS_CLOUD_ONLY);
        allocated_size = 0;
    }

    Some((
        ParsedRecord {
            is_dir,
            mtime_secs,
            flags,
            logical_size,
            allocated_size,
        },
        filtered_links,
    ))
}

fn parse_extension_data_sizes(rec: &[u8]) -> (u64, u64) {
    let Some((mut off, bounded)) = record_used_slice(rec) else {
        return (0, 0);
    };
    let mut logical = 0u64;
    let mut alloc = 0u64;

    while off.checked_add(16).is_some_and(|end| end <= bounded.len()) {
        let Ok(t_bytes) = bounded[off..off + 4].try_into() else {
            break;
        };
        let attr_type = u32::from_le_bytes(t_bytes);
        if attr_type == 0xFFFF_FFFF {
            break;
        }
        let Ok(len_bytes) = bounded[off + 4..off + 8].try_into() else {
            break;
        };
        let attr_len = u32::from_le_bytes(len_bytes) as usize;
        let Some(attr_end) = off.checked_add(attr_len) else {
            break;
        };
        if attr_len < 16 || attr_end > bounded.len() {
            break;
        }
        let attr = &bounded[off..attr_end];
        if attr_type == 0x80 && attr[9] == 0 {
            let (l, a) = parse_data_attr_sizes(attr);
            logical = logical.saturating_add(l);
            alloc = alloc.saturating_add(a);
        }
        off = attr_end;
    }

    (logical, alloc)
}

fn parse_data_attr_sizes(attr: &[u8]) -> (u64, u64) {
    let non_resident = attr[8];
    if non_resident == 0 {
        if attr.len() < 24 {
            return (0, 0);
        }
        let val_len = u32::from_le_bytes([attr[16], attr[17], attr[18], attr[19]]) as u64;
        return (val_len, val_len);
    }

    if attr.len() < 56 {
        return (0, 0);
    }
    let attr_flags = u16::from_le_bytes([attr[12], attr[13]]);
    let runs_off = u16::from_le_bytes([attr[32], attr[33]]) as usize;
    let alloc_size = u64::from_le_bytes(attr[40..48].try_into().unwrap());
    let real_size = u64::from_le_bytes(attr[48..56].try_into().unwrap());

    let effective_alloc = if (attr_flags & 0x8001) != 0 && runs_off >= 72 && attr.len() >= 72 {
        u64::from_le_bytes(attr[64..72].try_into().unwrap())
    } else {
        alloc_size
    };

    (real_size, effective_alloc)
}

fn extract_mft_data_runs(rec0: &[u8]) -> anyhow::Result<(Vec<(i64, u64)>, bool)> {
    if rec0.len() < 42 || &rec0[0..4] != b"FILE" {
        anyhow::bail!("MFT record #0 missing FILE signature");
    }
    let (mut off, bounded) =
        record_used_slice(rec0).context("Invalid MFT record #0 header bounds")?;
    let mut runs_result: Option<Vec<(i64, u64)>> = None;
    let mut has_attr_list = false;

    while off.checked_add(16).is_some_and(|end| end <= bounded.len()) {
        let attr_type = u32::from_le_bytes(bounded[off..off + 4].try_into()?);
        if attr_type == 0xFFFF_FFFF {
            break;
        }
        let attr_len = u32::from_le_bytes(bounded[off + 4..off + 8].try_into()?) as usize;
        let Some(attr_end) = off.checked_add(attr_len) else {
            anyhow::bail!("MFT attribute length overflow");
        };
        if attr_len < 16 || attr_end > bounded.len() {
            anyhow::bail!("MFT attribute extends beyond used record length");
        }
        let attr = &bounded[off..attr_end];
        if attr_type == 0x20 {
            has_attr_list = true;
        } else if attr_type == 0x80 && attr[8] == 1 && attr[9] == 0 && attr.len() >= 34 {
            let runs_off = u16::from_le_bytes([attr[32], attr[33]]) as usize;
            if runs_off < attr.len() {
                runs_result = Some(parse_data_runs(&attr[runs_off..])?);
            }
        }
        off = attr_end;
    }

    let runs = runs_result.context("No non-resident $DATA attribute in MFT record #0")?;
    Ok((runs, has_attr_list))
}

pub fn apply_usa_fixup(rec: &mut [u8]) -> anyhow::Result<()> {
    if rec.len() < USA_STRIDE || !rec.len().is_multiple_of(USA_STRIDE) {
        anyhow::bail!("Unsupported MFT record size {}", rec.len());
    }
    let usa_offset = u16::from_le_bytes([rec[4], rec[5]]) as usize;
    let usa_count = u16::from_le_bytes([rec[6], rec[7]]) as usize;
    let expected_count = (rec.len() / USA_STRIDE) + 1;
    let usa_end = usa_count
        .checked_mul(2)
        .and_then(|bytes| usa_offset.checked_add(bytes));
    if usa_count != expected_count || usa_end.is_none_or(|end| end > rec.len()) {
        anyhow::bail!("Invalid USA header bounds: count={usa_count}, expected={expected_count}");
    }
    let usn = [rec[usa_offset], rec[usa_offset + 1]];
    for i in 1..usa_count {
        let sector_end = i * USA_STRIDE;
        if rec[sector_end - 2] != usn[0] || rec[sector_end - 1] != usn[1] {
            anyhow::bail!("USA sequence number mismatch at stride {i}");
        }
        rec[sector_end - 2] = rec[usa_offset + i * 2];
        rec[sector_end - 1] = rec[usa_offset + i * 2 + 1];
    }
    Ok(())
}

pub fn parse_data_runs(bytes: &[u8]) -> anyhow::Result<Vec<(i64, u64)>> {
    let mut runs = Vec::new();
    let mut idx = 0usize;
    let mut current_lcn: i64 = 0;

    while idx < bytes.len() {
        let header = bytes[idx];
        idx += 1;
        if header == 0 {
            break;
        }
        let len_size = (header & 0x0F) as usize;
        let off_size = ((header >> 4) & 0x0F) as usize;
        let Some(entry_end) = len_size
            .checked_add(off_size)
            .and_then(|sz| idx.checked_add(sz))
        else {
            anyhow::bail!("Corrupt NTFS mapping pair length");
        };
        if len_size == 0 || len_size > 8 || off_size > 8 || entry_end > bytes.len() {
            anyhow::bail!("Truncated or malformed NTFS data run");
        }

        let mut cluster_count = 0u64;
        for i in 0..len_size {
            cluster_count |= (bytes[idx + i] as u64) << (8 * i);
        }
        if cluster_count == 0 {
            anyhow::bail!("Zero-length NTFS data run");
        }
        idx += len_size;

        if off_size == 0 {
            // Sparse run
            runs.push((-1, cluster_count));
        } else {
            let mut raw_off = 0i64;
            for i in 0..off_size {
                raw_off |= (bytes[idx + i] as i64) << (8 * i);
            }
            // Sign-extend if top bit of last byte is set
            if (bytes[idx + off_size - 1] & 0x80) != 0 && off_size < 8 {
                let shift = off_size * 8;
                raw_off |= !0i64 << shift;
            }
            idx += off_size;
            current_lcn = current_lcn
                .checked_add(raw_off)
                .filter(|&v| v >= 0)
                .context("NTFS data run LCN out of bounds")?;
            runs.push((current_lcn, cluster_count));
        }
    }

    Ok(runs)
}

fn read_exact_at(handle: HANDLE, offset: i64, buf: &mut [u8]) -> anyhow::Result<()> {
    let n = read_at(handle, offset, buf)?;
    if n < buf.len() {
        anyhow::bail!("Short read: got {n} of {} bytes", buf.len());
    }
    Ok(())
}

fn read_at(handle: HANDLE, offset: i64, buf: &mut [u8]) -> anyhow::Result<usize> {
    let mut new_pos = 0i64;
    let seek_ok = unsafe { SetFilePointerEx(handle, offset, &mut new_pos, FILE_BEGIN) != 0 };
    if !seek_ok {
        anyhow::bail!("SetFilePointerEx failed at {offset}");
    }
    let mut bytes_read = 0u32;
    let read_ok = unsafe {
        ReadFile(
            handle,
            buf.as_mut_ptr(),
            buf.len() as u32,
            &mut bytes_read,
            std::ptr::null_mut(),
        ) != 0
    };
    if !read_ok {
        anyhow::bail!("ReadFile failed at {offset}");
    }
    Ok(bytes_read as usize)
}

const fn align_up(val: usize, align: usize) -> usize {
    if align == 0 {
        return val;
    }
    let rem = val % align;
    if rem == 0 { val } else { val + (align - rem) }
}

const fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        let t = b;
        b = a % b;
        a = t;
    }
    a
}

const fn lcm(a: usize, b: usize) -> usize {
    if a == 0 || b == 0 {
        0
    } else {
        (a / gcd(a, b)) * b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_runs_decoder_handles_signed_offsets() {
        // Run 1: len_size=1 (0x10 clusters), off_size=2 (+0x1000)
        // Run 2: len_size=1 (0x08 clusters), off_size=1 (-0x10 = 0xF0)
        // Terminator: 0x00
        let raw = [0x21, 0x10, 0x00, 0x10, 0x11, 0x08, 0xF0, 0x00];
        let runs = parse_data_runs(&raw).unwrap();
        assert_eq!(runs, vec![(0x1000, 0x10), (0x0FF0, 0x08)]);

        let malformed = [0x21, 0x10, 0x00]; // truncated offset
        assert!(parse_data_runs(&malformed).is_err());
    }

    #[test]
    fn usa_fixup_restores_sector_endings() {
        let mut rec = vec![0u8; 1024];
        rec[0..4].copy_from_slice(b"FILE");
        rec[4..6].copy_from_slice(&48u16.to_le_bytes()); // usa_offset
        rec[6..8].copy_from_slice(&3u16.to_le_bytes()); // usn + 2 sectors
        // USN = [0xAA, 0xBB], sector1 orig = [0x11, 0x22], sector2 orig = [0x33, 0x44]
        rec[48..50].copy_from_slice(&[0xAA, 0xBB]);
        rec[50..52].copy_from_slice(&[0x11, 0x22]);
        rec[52..54].copy_from_slice(&[0x33, 0x44]);
        rec[510..512].copy_from_slice(&[0xAA, 0xBB]);
        rec[1022..1024].copy_from_slice(&[0xAA, 0xBB]);

        apply_usa_fixup(&mut rec).unwrap();
        assert_eq!(&rec[510..512], &[0x11, 0x22]);
        assert_eq!(&rec[1022..1024], &[0x33, 0x44]);
    }

    #[test]
    fn usa_fixup_handles_4k_records_with_512b_stride_and_rejects_short_count() {
        let mut rec = vec![0u8; 4096];
        rec[0..4].copy_from_slice(b"FILE");
        rec[4..6].copy_from_slice(&48u16.to_le_bytes());
        rec[6..8].copy_from_slice(&9u16.to_le_bytes()); // usn + 8 x 512B strides
        rec[48..50].copy_from_slice(&[0xCC, 0xDD]);
        for stride in 1..=8usize {
            let saved = [stride as u8, 0xEE];
            rec[48 + stride * 2..48 + stride * 2 + 2].copy_from_slice(&saved);
            let end = stride * 512;
            rec[end - 2..end].copy_from_slice(&[0xCC, 0xDD]);
        }

        apply_usa_fixup(&mut rec).unwrap();
        for stride in 1..=8usize {
            let end = stride * 512;
            assert_eq!(&rec[end - 2..end], &[stride as u8, 0xEE]);
        }

        let mut bad = vec![0u8; 1024];
        bad[0..4].copy_from_slice(b"FILE");
        bad[4..6].copy_from_slice(&48u16.to_le_bytes());
        bad[6..8].copy_from_slice(&2u16.to_le_bytes()); // invalid: expects 3
        bad[48..50].copy_from_slice(&[0xAA, 0xBB]);
        bad[510..512].copy_from_slice(&[0xAA, 0xBB]);
        assert!(apply_usa_fixup(&mut bad).is_err());
    }
}
