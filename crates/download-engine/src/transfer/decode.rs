//! Decoding a file the server sent with `Content-Encoding: gzip` (ADR-031).
//!
//! The coded bytes are downloaded, resumed and verified like any other file;
//! only once they are complete is the gzip stream expanded. A browser does
//! the same before it shows the file, so DKM saves what the browser would.
use super::disk;
use flate2::{Crc, read::GzDecoder};
use sha2::{Digest, Sha256};
use shared_types::DownloadError as Error;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
};
use tokio_util::sync::CancellationToken;

const CHUNK: usize = 256 * 1024;

/// Expand the gzip stream in `coded` (read from its start) into `out`,
/// which is truncated first. Returns the digest and length of the decoded
/// bytes. A corrupt, truncated or trailing-garbage stream is an integrity
/// failure, never a shorter file.
pub(super) fn gunzip(
    coded: &File,
    out: &mut File,
    token: &CancellationToken,
) -> Result<([u8; 32], u64), Error> {
    let mut input = coded;
    input
        .seek(SeekFrom::Start(0))
        .map_err(disk("rewind coded"))?;
    out.set_len(0).map_err(disk("reset decoded"))?;
    out.seek(SeekFrom::Start(0))
        .map_err(disk("rewind decoded"))?;
    let mut decoder = GzDecoder::new(std::io::BufReader::with_capacity(CHUNK, input));
    let mut hash = Sha256::new();
    let mut crc = Crc::new();
    let mut buf = vec![0u8; CHUNK];
    let mut total = 0u64;
    loop {
        if token.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let n = match decoder.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            // flate2 reports bad data, a bad CRC or length and early EOF here.
            Err(_) => return Err(Error::Integrity),
        };
        hash.update(&buf[..n]);
        crc.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(disk("write decoded"))?;
        total += n as u64;
    }
    // One gzip member is the whole body; anything after it is not the file.
    let mut rest = decoder.into_inner();
    if rest.read(&mut [0u8; 1]).map_err(disk("read coded"))? != 0 {
        return Err(Error::Integrity);
    }
    // flate2 accepts a stream whose trailer was cut short, so check the
    // trailer here: the CRC-32 and length (mod 2^32) of what was produced.
    let mut trailer = [0u8; 8];
    let mut coded = coded;
    let len = coded.metadata().map_err(disk("inspect coded"))?.len();
    if len < 18 {
        return Err(Error::Integrity);
    }
    coded
        .seek(SeekFrom::Start(len - 8))
        .map_err(disk("seek trailer"))?;
    coded
        .read_exact(&mut trailer)
        .map_err(disk("read trailer"))?;
    let [c0, c1, c2, c3, l0, l1, l2, l3] = trailer;
    if u32::from_le_bytes([c0, c1, c2, c3]) != crc.sum()
        || u32::from_le_bytes([l0, l1, l2, l3]) != total as u32
    {
        return Err(Error::Integrity);
    }
    out.flush().map_err(disk("flush decoded"))?;
    Ok((hash.finalize().into(), total))
}

/// Copy `from` over `to` from the start, leaving `to` exactly as long.
/// Keeps the journal's partial file (and its identity) for the result.
pub(super) fn replace(
    from: &mut File,
    to: &mut File,
    token: &CancellationToken,
) -> Result<(), Error> {
    from.seek(SeekFrom::Start(0))
        .map_err(disk("rewind decoded"))?;
    to.set_len(0).map_err(disk("reset partial"))?;
    to.seek(SeekFrom::Start(0))
        .map_err(disk("rewind partial"))?;
    let mut buf = vec![0u8; CHUNK];
    loop {
        if token.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let n = from.read(&mut buf).map_err(disk("read decoded"))?;
        if n == 0 {
            break;
        }
        to.write_all(&buf[..n]).map_err(disk("write partial"))?;
    }
    to.flush().map_err(disk("flush partial"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};

    fn gz(data: &[u8]) -> Vec<u8> {
        let mut e = GzEncoder::new(Vec::new(), Compression::default());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }
    fn file(bytes: &[u8]) -> File {
        let mut f = tempfile::tempfile().unwrap();
        f.write_all(bytes).unwrap();
        f
    }

    #[test]
    fn expands_to_the_original_bytes_and_digest() {
        let data: Vec<u8> = (0..700_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let coded = file(&gz(&data));
        let mut out = file(b"stale content that must go");
        let (digest, len) = gunzip(&coded, &mut out, &CancellationToken::new()).unwrap();
        assert_eq!(len, data.len() as u64);
        assert_eq!(digest, <[u8; 32]>::from(Sha256::digest(&data)));
        let mut back = Vec::new();
        out.seek(SeekFrom::Start(0)).unwrap();
        out.read_to_end(&mut back).unwrap();
        assert_eq!(back, data);

        let mut part = file(&gz(&data));
        replace(&mut out, &mut part, &CancellationToken::new()).unwrap();
        let mut copied = Vec::new();
        part.seek(SeekFrom::Start(0)).unwrap();
        part.read_to_end(&mut copied).unwrap();
        assert_eq!(copied, data);
    }

    #[test]
    fn truncated_corrupt_or_padded_streams_fail_integrity() {
        let good = gz(b"MZ an installer body");
        let cut = &good[..good.len() - 3];
        let mut flipped = good.clone();
        let mid = flipped.len() / 2;
        flipped[mid] ^= 0xff;
        let mut padded = good.clone();
        padded.extend_from_slice(b"junk");
        for bad in [cut, &flipped[..], &padded[..], b"not gzip at all"] {
            let mut out = tempfile::tempfile().unwrap();
            assert_eq!(
                gunzip(&file(bad), &mut out, &CancellationToken::new()),
                Err(Error::Integrity)
            );
        }
    }

    #[test]
    fn stops_when_cancelled() {
        let token = CancellationToken::new();
        token.cancel();
        let mut out = tempfile::tempfile().unwrap();
        assert_eq!(
            gunzip(&file(&gz(b"x")), &mut out, &token),
            Err(Error::Cancelled)
        );
    }
}
