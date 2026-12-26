//! Reader for the unencrypted members of standard HotS replay archives.
//! Port of internal/hots/replay/mpq.go. The MPQ directory format uses two
//! fixed tables. Never follow paths or extract members to disk.
use anyhow::{bail, ensure, Context, Result};
use bzip2::read::BzDecoder;
use flate2::read::ZlibDecoder;
use std::io::Read;
use std::num::Wrapping;

pub(super) const MAX_REPLAY: usize = 64 << 20;
const EXISTS: u32 = 0x8000_0000;
const COMPRESSED: u32 = 0x0200;
const SINGLE_UNIT: u32 = 0x0100_0000;
const SECTOR_CRC: u32 = 0x0400_0000;

const fn lookup_table() -> [u32; 1280] {
    let mut table = [0; 1280];
    let mut seed = 0x0010_0001u32;
    let mut i = 0;
    while i < 256 {
        let mut p = i;
        while p < table.len() {
            seed = (seed * 125 + 3) % 0x2a_aaab;
            let high = (seed & 0xffff) << 16;
            seed = (seed * 125 + 3) % 0x2a_aaab;
            table[p] = high | (seed & 0xffff);
            p += 256;
        }
        i += 1;
    }
    table
}

static TABLE: [u32; 1280] = lookup_table();

fn name_hash(name: &str, kind: usize) -> u32 {
    let mut a = Wrapping(0x7fed_7fedu32);
    let mut b = Wrapping(0xeeee_eeeeu32);
    for byte in name.bytes() {
        let ch = if byte == b'/' {
            b'\\'
        } else {
            byte.to_ascii_uppercase()
        };
        a = Wrapping(TABLE[kind * 256 + ch as usize]) ^ (a + b);
        b = Wrapping(ch as u32) + a + b + (b << 5) + Wrapping(3);
    }
    a.0
}

fn slice(data: &[u8], offset: usize, len: usize) -> Result<&[u8]> {
    data.get(offset..offset.saturating_add(len))
        .context("MPQ block out of bounds")
}

fn word(data: &[u8], offset: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(slice(data, offset, 4)?.try_into()?))
}

fn directory(data: &[u8], name: &str, offset: u32, count: u32) -> Result<Vec<[u32; 4]>> {
    ensure!((1..=65536).contains(&count), "invalid MPQ table length");
    let bytes = slice(data, offset as usize, count as usize * 16)?;
    let mut key = Wrapping(name_hash(name, 3));
    let mut seed = Wrapping(0xeeee_eeeeu32);
    let mut table = Vec::with_capacity(count as usize);
    for row in bytes.chunks_exact(16) {
        let mut fields = [0; 4];
        for (i, field) in fields.iter_mut().enumerate() {
            seed += Wrapping(TABLE[0x400 + (key.0 & 255) as usize]);
            *field = word(row, i * 4)? ^ (key + seed).0;
            key = ((!key << 21) + Wrapping(0x1111_1111)) | (key >> 11);
            seed = Wrapping(*field) + seed + (seed << 5) + Wrapping(3);
        }
        table.push(fields);
    }
    Ok(table)
}

// A sector can expand by at most its own advertised length. This also prevents
// a corrupt multi-sector member from claiming the full limit in each sector.
fn append_unit(dst: &mut Vec<u8>, raw: &[u8], expected: usize, compressed: bool) -> Result<()> {
    let start = dst.len();
    if compressed && raw.len() < expected {
        let (codec, input) = raw
            .split_first()
            .context("missing MPQ compression header")?;
        let limit = expected as u64 + 1;
        match *codec {
            0x02 => ZlibDecoder::new(input).take(limit).read_to_end(dst)?,
            0x10 => BzDecoder::new(input).take(limit).read_to_end(dst)?,
            _ => bail!("unsupported MPQ compression 0x{codec:02x}"),
        };
    } else {
        ensure!(raw.len() == expected, "invalid MPQ storage size");
        dst.extend_from_slice(raw);
    }
    ensure!(dst.len() - start == expected, "invalid MPQ decoded length");
    Ok(())
}

pub fn read_mpq_member(data: &[u8], name: &str) -> Result<Vec<u8>> {
    ensure!(
        (32..=MAX_REPLAY).contains(&data.len()),
        "invalid replay size"
    );
    let start = if data.starts_with(b"MPQ\x1b") {
        word(data, 8)? as usize
    } else {
        0
    };
    let archive = data.get(start..).context("invalid MPQ header position")?;
    let header = slice(archive, 0, 32)?;
    ensure!(header.starts_with(b"MPQ\x1a"), "invalid MPQ signature");
    let shift = u16::from_le_bytes([header[14], header[15]]);
    ensure!(shift <= 10, "unsupported sector size");
    let hashes = directory(
        archive,
        "(hash table)",
        word(header, 16)?,
        word(header, 24)?,
    )?;
    let blocks = directory(
        archive,
        "(block table)",
        word(header, 20)?,
        word(header, 28)?,
    )?;
    let wanted = (name_hash(name, 1), name_hash(name, 2));
    let mut entries = hashes.iter().filter(|row| (row[0], row[1]) == wanted);
    let id = entries
        .next()
        .with_context(|| format!("MPQ member {name} missing"))?[3];
    ensure!(entries.next().is_none(), "ambiguous MPQ member");
    let &[offset, packed_size, size, flags] =
        blocks.get(id as usize).context("invalid MPQ member")?;
    let size = size as usize;
    ensure!(
        flags & EXISTS != 0 && (1..=MAX_REPLAY).contains(&size),
        "invalid MPQ size"
    );
    ensure!(
        flags & (0x0001_0000 | 0x0100) == 0,
        "encrypted and PKWARE members are unsupported"
    );
    let packed = slice(archive, offset as usize, packed_size as usize)?;
    let mut output = Vec::with_capacity(size);
    if flags & SINGLE_UNIT != 0 || flags & COMPRESSED == 0 {
        append_unit(&mut output, packed, size, flags & COMPRESSED != 0)?;
    } else {
        let sector_size = 512usize << shift;
        let count = size.div_ceil(sector_size);
        let table_len = 4 * (count + 1 + usize::from(flags & SECTOR_CRC != 0));
        ensure!(packed.len() >= table_len, "truncated MPQ sector table");
        let mut lo = word(packed, 0)? as usize;
        ensure!(lo >= table_len, "MPQ sector overlaps directory");
        for i in 1..=count {
            let hi = word(packed, i * 4)? as usize;
            let sector = packed.get(lo..hi).context("corrupt MPQ sector offsets")?;
            let expected = sector_size.min(size - output.len());
            append_unit(&mut output, sector, expected, true)?;
            lo = hi;
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn compression_and_expansion_limits() {
        let sample = [42; 2048];
        let mut zlib = flate2::write::ZlibEncoder::new(vec![2], flate2::Compression::default());
        let mut bz = bzip2::write::BzEncoder::new(vec![16], bzip2::Compression::default());
        zlib.write_all(&sample).unwrap();
        bz.write_all(&sample).unwrap();
        for packed in [zlib.finish().unwrap(), bz.finish().unwrap()] {
            let mut out = Vec::new();
            append_unit(&mut out, &packed, sample.len(), true).unwrap();
            assert_eq!(out.as_slice(), sample.as_slice());
            out.clear();
            assert!(append_unit(&mut out, &packed, 256, true).is_err());
            assert!(out.len() <= 257);
        }
    }
}
