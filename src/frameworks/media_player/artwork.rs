/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! Finding album artwork for songs in the host music library: pictures
//! embedded in the audio file's tags (ID3v2 `APIC`/`PIC` for MP3, `covr` for
//! MP4/M4A), or else an image file in the song's folder (`Folder.jpg` etc.).
//!
//! The result is the encoded image (JPEG/PNG), for decoding with
//! [crate::image::Image::from_bytes].

use crate::image::Image;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Tags bigger than this are assumed to be broken.
const MAX_TAG_SIZE: u64 = 32 * 1024 * 1024;

/// Find artwork for the audio file at `path`. `embedded_hint` should be
/// `false` if the library says the file has no embedded artwork, which avoids
/// reading the file.
pub fn find_artwork(path: &Path, embedded_hint: bool) -> Option<Vec<u8>> {
    if embedded_hint {
        if let Some(art) = embedded_artwork(path) {
            return Some(art);
        }
    }
    folder_artwork(path)
}

/// Read the picture embedded in an audio file's tags, if any.
pub fn embedded_artwork(path: &Path) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let mut magic = [0u8; 8];
    file.read_exact(&mut magic).ok()?;
    file.seek(SeekFrom::Start(0)).ok()?;
    let art = if &magic[0..3] == b"ID3" {
        id3v2_picture(&mut file)
    } else if &magic[4..8] == b"ftyp" {
        mp4_cover(&mut file)
    } else {
        None
    };
    art.filter(|data| looks_like_image(data))
}

fn looks_like_image(data: &[u8]) -> bool {
    data.starts_with(&[0xFF, 0xD8]) // JPEG
        || data.starts_with(b"\x89PNG")
        || data.starts_with(b"GIF8")
        || data.starts_with(b"BM")
}

/// Look for an image file next to the song, like the ones Windows Media Player
/// and other tools leave in album folders.
fn folder_artwork(path: &Path) -> Option<Vec<u8>> {
    let dir = path.parent()?;
    const NAMES: &[&str] = &[
        "Folder.jpg",
        "folder.jpg",
        "Cover.jpg",
        "cover.jpg",
        "Front.jpg",
        "front.jpg",
        "AlbumArt.jpg",
        "folder.png",
        "cover.png",
        "front.png",
    ];
    for name in NAMES {
        let candidate = dir.join(name);
        if let Ok(data) = std::fs::read(&candidate) {
            if looks_like_image(&data) {
                return Some(data);
            }
        }
    }
    None
}

fn syncsafe(b: &[u8]) -> u32 {
    ((b[0] as u32 & 0x7f) << 21)
        | ((b[1] as u32 & 0x7f) << 14)
        | ((b[2] as u32 & 0x7f) << 7)
        | (b[3] as u32 & 0x7f)
}

/// Undo ID3v2 "unsynchronisation" (0xFF 0x00 → 0xFF).
fn unsync(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        out.push(data[i]);
        if data[i] == 0xFF && data.get(i + 1) == Some(&0x00) {
            i += 1;
        }
        i += 1;
    }
    out
}

/// Parse an ID3v2.2/2.3/2.4 tag at the start of `file` and return the front
/// cover picture, or else the first picture.
fn id3v2_picture(file: &mut File) -> Option<Vec<u8>> {
    let mut header = [0u8; 10];
    file.read_exact(&mut header).ok()?;
    let version = header[3];
    let flags = header[5];
    let size = syncsafe(&header[6..10]) as u64;
    if !(2..=4).contains(&version) || size > MAX_TAG_SIZE {
        return None;
    }
    let mut tag = vec![0u8; size as usize];
    let read = file.read(&mut tag).ok()?;
    tag.truncate(read);
    // In v2.2/2.3, unsynchronisation applies to the whole tag.
    if flags & 0x80 != 0 && version < 4 {
        tag = unsync(&tag);
    }

    let mut pos = 0usize;
    // Skip the extended header.
    if flags & 0x40 != 0 && version >= 3 {
        let ext = tag.get(0..4)?;
        pos = if version == 3 {
            4 + u32::from_be_bytes(ext.try_into().unwrap()) as usize
        } else {
            syncsafe(ext) as usize
        };
    }

    let mut first: Option<Vec<u8>> = None;
    let (id_len, header_len) = if version == 2 { (3, 6) } else { (4, 10) };
    while pos + header_len <= tag.len() {
        let id = &tag[pos..pos + id_len];
        if id[0] == 0 {
            break; // padding
        }
        let (frame_size, frame_flags) = if version == 2 {
            let s = &tag[pos + 3..pos + 6];
            (
                ((s[0] as usize) << 16) | ((s[1] as usize) << 8) | s[2] as usize,
                0u8,
            )
        } else if version == 3 {
            let s: [u8; 4] = tag[pos + 4..pos + 8].try_into().unwrap();
            (u32::from_be_bytes(s) as usize, tag[pos + 9])
        } else {
            (syncsafe(&tag[pos + 4..pos + 8]) as usize, tag[pos + 9])
        };
        let start = pos + header_len;
        let end = start.checked_add(frame_size)?;
        if end > tag.len() {
            break;
        }
        let is_picture = (version == 2 && id == b"PIC") || (version >= 3 && id == b"APIC");
        if is_picture {
            let mut body: Vec<u8> = tag[start..end].to_vec();
            let mut skip_frame = false;
            if version == 3 {
                // compression or encryption
                if frame_flags & 0xC0 != 0 {
                    skip_frame = true;
                }
            } else if version == 4 {
                if frame_flags & 0x0C != 0 {
                    skip_frame = true;
                }
                if frame_flags & 0x01 != 0 && body.len() >= 4 {
                    body.drain(0..4); // data length indicator
                }
                if frame_flags & 0x02 != 0 {
                    body = unsync(&body);
                }
            }
            if !skip_frame {
                if let Some((pic_type, data)) = parse_picture_frame(&body, version) {
                    if pic_type == 3 {
                        return Some(data);
                    }
                    if first.is_none() {
                        first = Some(data);
                    }
                }
            }
        }
        pos = end;
    }
    first
}

/// Parse the body of an `APIC`/`PIC` frame into (picture type, image data).
fn parse_picture_frame(body: &[u8], version: u8) -> Option<(u8, Vec<u8>)> {
    let encoding = *body.first()?;
    let mut pos = 1;
    if version == 2 {
        pos += 3; // image format, e.g. "JPG"
    } else {
        // MIME type, Latin-1, NUL-terminated
        let len = body[pos..].iter().position(|&b| b == 0)?;
        pos += len + 1;
    }
    let pic_type = *body.get(pos)?;
    pos += 1;
    // Description, terminated according to the text encoding.
    let wide = encoding == 1 || encoding == 2;
    if wide {
        loop {
            let pair = body.get(pos..pos + 2)?;
            pos += 2;
            if pair == [0, 0] {
                break;
            }
        }
    } else {
        let len = body[pos..].iter().position(|&b| b == 0)?;
        pos += len + 1;
    }
    let data = body.get(pos..)?;
    // Some taggers write the description terminator twice, or pad oddly; find
    // the real start of the image if it's close by.
    let data = match (0..data.len().min(8)).find(|&i| looks_like_image(&data[i..])) {
        Some(i) => &data[i..],
        None => data,
    };
    Some((pic_type, data.to_vec()))
}

/// Read an MP4 box header at the current position: (type, total size,
/// header size). Size 0 means "to the end of the parent".
fn mp4_box_header(file: &mut File, parent_end: u64) -> Option<([u8; 4], u64, u64)> {
    let start = file.stream_position().ok()?;
    let mut h = [0u8; 8];
    file.read_exact(&mut h).ok()?;
    let mut size = u32::from_be_bytes(h[0..4].try_into().unwrap()) as u64;
    let kind: [u8; 4] = h[4..8].try_into().unwrap();
    let mut header = 8;
    if size == 1 {
        let mut big = [0u8; 8];
        file.read_exact(&mut big).ok()?;
        size = u64::from_be_bytes(big);
        header = 16;
    } else if size == 0 {
        size = parent_end - start;
    }
    if size < header || start + size > parent_end {
        return None;
    }
    Some((kind, size, header))
}

/// Find a child box of type `kind` between the current position and `end`,
/// returning its (content start, content end) and leaving the file at its
/// content start.
fn mp4_find_child(file: &mut File, end: u64, kind: &[u8; 4]) -> Option<(u64, u64)> {
    loop {
        let start = file.stream_position().ok()?;
        if start + 8 > end {
            return None;
        }
        let (k, size, header) = mp4_box_header(file, end)?;
        if &k == kind {
            return Some((start + header, start + size));
        }
        file.seek(SeekFrom::Start(start + size)).ok()?;
    }
}

/// Get the `covr` picture from moov/udta/meta/ilst.
fn mp4_cover(file: &mut File) -> Option<Vec<u8>> {
    let file_end = file.seek(SeekFrom::End(0)).ok()?;
    file.seek(SeekFrom::Start(0)).ok()?;
    let (_, moov_end) = mp4_find_child(file, file_end, b"moov")?;
    let (_, udta_end) = mp4_find_child(file, moov_end, b"udta")?;
    let (meta_start, meta_end) = mp4_find_child(file, udta_end, b"meta")?;
    // `meta` is normally a "full box" with 4 bytes of version/flags first, but
    // QuickTime-style files leave them out.
    let mut peek = [0u8; 8];
    file.read_exact(&mut peek).ok()?;
    let children_start = if &peek[4..8] == b"hdlr" {
        meta_start
    } else {
        meta_start + 4
    };
    file.seek(SeekFrom::Start(children_start)).ok()?;
    let (_, ilst_end) = mp4_find_child(file, meta_end, b"ilst")?;
    let (_, covr_end) = mp4_find_child(file, ilst_end, b"covr")?;
    let (data_start, data_end) = mp4_find_child(file, covr_end, b"data")?;
    // 4 bytes type indicator + 4 bytes locale, then the image.
    let len = data_end.checked_sub(data_start + 8)?;
    if len > MAX_TAG_SIZE {
        return None;
    }
    file.seek(SeekFrom::Start(data_start + 8)).ok()?;
    let mut data = vec![0u8; len as usize];
    file.read_exact(&mut data).ok()?;
    Some(data)
}

/// Scale an image to fit inside `width`×`height` (keeping its aspect ratio),
/// centred on a transparent canvas of exactly that size. Each output pixel is
/// the average of the source pixels it covers, so downscaling looks smooth.
pub fn scale_to_fit(image: &Image, width: u32, height: u32) -> Image {
    let (sw, sh) = image.dimensions();
    let (width, height) = (width.max(1), height.max(1));
    let mut out = vec![0u8; width as usize * height as usize * 4];
    if sw == 0 || sh == 0 {
        return Image::from_pixel_vec(out, (width, height));
    }
    let scale = (width as f64 / sw as f64).min(height as f64 / sh as f64);
    let dw = ((sw as f64 * scale).round() as u32).clamp(1, width);
    let dh = ((sh as f64 * scale).round() as u32).clamp(1, height);
    let (ox, oy) = ((width - dw) / 2, (height - dh) / 2);
    let src = image.pixels();
    for y in 0..dh {
        let y0 = (y as f64 / dh as f64 * sh as f64) as u32;
        let y1 = (((y + 1) as f64 / dh as f64 * sh as f64).ceil() as u32).clamp(y0 + 1, sh);
        for x in 0..dw {
            let x0 = (x as f64 / dw as f64 * sw as f64) as u32;
            let x1 = (((x + 1) as f64 / dw as f64 * sw as f64).ceil() as u32).clamp(x0 + 1, sw);
            let mut sum = [0u32; 4];
            for sy in y0..y1 {
                let row = sy as usize * sw as usize * 4;
                for sx in x0..x1 {
                    let i = row + sx as usize * 4;
                    for c in 0..4 {
                        sum[c] += src[i + c] as u32;
                    }
                }
            }
            let n = (y1 - y0) * (x1 - x0);
            let o = ((y + oy) as usize * width as usize + (x + ox) as usize) * 4;
            for c in 0..4 {
                out[o + c] = ((sum[c] + n / 2) / n) as u8;
            }
        }
    }
    Image::from_pixel_vec(out, (width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsync_works() {
        assert_eq!(
            unsync(&[1, 0xFF, 0, 2, 0xFF, 0xE0]),
            vec![1, 0xFF, 2, 0xFF, 0xE0]
        );
    }

    #[test]
    fn apic_v3_parses() {
        // encoding 0, "image/jpeg\0", type 3, "desc\0", data
        let mut body = vec![0u8];
        body.extend_from_slice(b"image/jpeg\0");
        body.push(3);
        body.extend_from_slice(b"desc\0");
        body.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0xE0]);
        let (t, d) = parse_picture_frame(&body, 3).unwrap();
        assert_eq!(t, 3);
        assert_eq!(d, vec![0xFF, 0xD8, 0xFF, 0xE0]);
    }

    #[test]
    fn apic_utf16_description_parses() {
        let mut body = vec![1u8];
        body.extend_from_slice(b"image/png\0");
        body.push(0);
        body.extend_from_slice(&[0xFF, 0xFE, b'a', 0, 0, 0]);
        body.extend_from_slice(b"\x89PNG....");
        let (t, d) = parse_picture_frame(&body, 3).unwrap();
        assert_eq!(t, 0);
        assert!(d.starts_with(b"\x89PNG"));
    }
}
