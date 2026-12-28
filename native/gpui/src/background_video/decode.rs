//! Pair FFmpeg showinfo timestamps with complete frames from the output pipe.
use super::*;

const STAMP_CAPACITY: usize = 8;

#[derive(Clone, Copy, Debug)]
struct Stamp { sequence: u64, seconds: f64 }
#[derive(Default)]
struct Stamps { scanned: usize, timebase: Option<(u64, u64)>, queue: VecDeque<Stamp>, next: u64,
    last_seconds: Option<f64>, expected_format: Option<&'static str> }
fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    line.split_once(key)?.1.split_whitespace().next()
}
impl Stamps {
    fn consume_lines(&mut self, lines: &mut Vec<u8>, info: VideoInfo) -> Result<(), String> {
        while self.queue.len() < STAMP_CAPACITY {
            let Some(delta) = lines[self.scanned..].iter().position(|b| *b == b'\n') else {
                self.scanned = lines.len();
                break;
            };
            let end = self.scanned + delta;
            self.line(std::str::from_utf8(&lines[..=end]).map_err(|_| "invalid video diagnostic encoding")?, info)?;
            lines.drain(..=end);
            self.scanned = 0;
        }
        Ok(())
    }
    fn line(&mut self, line: &str, info: VideoInfo) -> Result<(), String> {
        if !line.starts_with("[Parsed_showinfo_") { return Ok(()); }
        if let Some(value) = field(line, "config in time_base:") {
            let (num, den) = value.strip_suffix(',').unwrap_or(value).split_once('/').ok_or("invalid video time base")?;
            let pair = (num.parse::<u64>().map_err(|_| "invalid video time base")?, den.parse::<u64>().map_err(|_| "invalid video time base")?);
            if pair.0 == 0 || pair.1 == 0 || self.timebase.is_some_and(|old| old != pair) { return Err("video time base changed".into()); }
            self.timebase = Some(pair); return Ok(());
        }
        let Some(n) = field(line, " n:") else { return Ok(()); };
        let sequence = n.parse::<u64>().map_err(|_| "invalid video frame identity")?;
        let pts = field(line, " pts:").ok_or("video frame PTS unavailable")?.parse::<i64>().map_err(|_| "invalid video frame PTS")?;
        let (num, den) = self.timebase.ok_or("video time base unavailable")?;
        let seconds = pts as f64 * num as f64 / den as f64;
        let shape = field(line, " s:").ok_or("video frame dimensions unavailable")?;
        let expected = format!("{}x{}", info.width, info.height);
        if sequence != self.next || !seconds.is_finite() || self.last_seconds.is_some_and(|last| seconds < last)
            || shape != expected || field(line, " fmt:") != Some(self.expected_format.unwrap_or("rgba")) || self.queue.len() >= STAMP_CAPACITY {
            return Err("video frame identity, dimensions, PTS or metadata budget changed".into());
        }
        self.next = self.next.checked_add(1).ok_or("video sequence exhausted")?;
        self.last_seconds = Some(seconds); self.queue.push_back(Stamp { sequence, seconds }); Ok(())
    }
}

impl VideoInfo {
    fn frame(self, source: u64, offset: u64, stamp: Stamp, pixels: Vec<u8>, recycle: SyncSender<Vec<u8>>) -> VideoFrame {
        let (rgba, yuv) = match self.format {
            FrameFormat::Rgba => (pixels, None),
            FrameFormat::Yuv420 => {
                let width = self.width as usize;
                let chroma = width / 2;
                let y_size = width * self.height as usize;
                let uv_size = chroma * (self.height / 2) as usize;
                (Vec::new(), Some(Yuv420Frame {
                    data: pixels, y_stride: width, u_offset: y_size, u_stride: chroma,
                    v_offset: y_size + uv_size, v_stride: chroma, info: self.yuv.expect("yuv metadata"),
                }))
            }
        };
        VideoFrame { source, sequence: offset + stamp.sequence, pts_seconds: stamp.seconds,
            width: self.width, height: self.height, rgba, yuv, recycle: Some(recycle) }
    }
}

pub(super) fn decode(state: &Shared, source: u64, info: VideoInfo, tx: &SyncSender<VideoFrame>, delivered: &mut u64) -> Result<(), String> {
    let offset = *delivered;
    let mut slot = state.process.lock().map_err(|_| "video process owner poisoned")?;
    let process = slot.as_mut().ok_or("video decoder owner unavailable")?;
    let frame_bytes = info.frame_bytes()?;
    // One spare allocation local to this fixed-size FFmpeg stream.
    let (recycle, spare) = mpsc::sync_channel(1);
    let mut data = Vec::new();
    let mut filled = 0;
    let mut stamps = Stamps { expected_format: Some(info.format.showinfo()), ..Default::default() };
    let mut lines = Vec::new();
    let mut scratch = vec![0u8; 64 * 1024]; let mut failure = None; let mut produced = 0_u64;
    loop {
        let stop = state.stop.load(Ordering::Acquire) || failure.is_some();
        poll_process(process, stop)?;
        let read_stdout = stop || (filled < frame_bytes && (!state.paused.load(Ordering::Acquire) || produced == 0));
        let mut progress = false;
        if !process.out_end && read_stdout {
            // Keep partial reads in their final allocation. On shutdown drain into
            // scratch instead of allocating another full-sized image.
            let dst = if stop { &mut scratch[..] } else {
                if data.is_empty() { data = spare.try_recv().unwrap_or_else(|_| vec![0; frame_bytes]); }
                &mut data[filled..]
            };
            if let Some(n) = read_pipe(process.stdout.as_mut().unwrap(), dst)? {
                if n == 0 { process.out_end = true; }
                else if !stop { filled += n; }
                progress = true;
            }
        }
        // Consume buffered complete lines before reading; metadata and RGBA both backpressure.
        if !stop && failure.is_none() {
            if let Err(error) = stamps.consume_lines(&mut lines, info) { failure = Some(error); }
        }
        let read_stderr = stop || (failure.is_none() && stamps.queue.len() < STAMP_CAPACITY);
        if !process.err_end && read_stderr {
            if let Some(n) = read_pipe(process.stderr.as_mut().unwrap(), &mut scratch)? {
                if n == 0 { process.err_end = true; }
                else if !stop { lines.extend_from_slice(&scratch[..n]); }
                progress = true;
            }
        }
        if !stop && failure.is_none() {
            if let Err(error) = stamps.consume_lines(&mut lines, info) { failure = Some(error); }
            if process.status.is_some() && process.err_end && filled == frame_bytes && stamps.queue.is_empty() {
                failure = Some("video frame has no matching PTS".into());
            }
        }
        if !stop && failure.is_none() && filled == frame_bytes {
            if let Some(stamp) = stamps.queue.pop_front() {
                let pixels = std::mem::take(&mut data);
                filled = 0;
                let frame = info.frame(source, offset, stamp, pixels, recycle.clone());
                state.queued.fetch_add(1, Ordering::AcqRel);
                if tx.send(frame).is_ok() { produced += 1; *delivered += 1; state.signal(); }
                else { state.queued.fetch_sub(1, Ordering::AcqRel); }
                progress = true;
            }
        }
        if process.out_end && process.err_end && process.status.is_some() {
            if !stop && failure.is_none() && (filled != 0 || !stamps.queue.is_empty()) {
                failure = Some("video ended with an incomplete frame/PTS pair".into());
            }
            break;
        }
        if !progress { wait_pipes(process, read_stdout && (stop || filled < frame_bytes), read_stderr)?; }
    }
    let status = process.status.unwrap(); *slot = None;
    if let Some(error) = failure { return Err(error); }
    if state.stop.load(Ordering::Acquire) { return Ok(()); }
    if !status.success() || produced == 0 { return Err("video decoder failed or produced no complete frames".into()); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actual_pts_pairing_and_color_metadata_are_strict() {
        let info = VideoInfo { width: 16, height: 8, format: FrameFormat::Rgba, yuv: None }; let mut stamps = Stamps::default();
        stamps.line("[Parsed_showinfo_2 @ 0x1] config in time_base: 1/1000, frame_rate: 0/0", info).unwrap();
        stamps.line("[Parsed_showinfo_2 @ 0x1] n: 0 pts: 120 pts_time:0.12 fmt:rgba s:16x8", info).unwrap();
        stamps.line("[Parsed_showinfo_2 @ 0x1] n: 1 pts: 180 pts_time:0.18 fmt:rgba s:16x8", info).unwrap();
        assert_eq!(stamps.queue.pop_front().unwrap().seconds, 0.12);
        assert_eq!(stamps.queue.pop_front().unwrap().sequence, 1);
        assert!(stamps.line("[Parsed_showinfo_2 @ 0x1] n: 2 pts: 100 fmt:rgba s:16x8", info).is_err());
        let metadata = br#"{"streams":[{"width":16,"height":8,"color_primaries":"bt709","color_transfer":"bt709","color_space":"bt709"}]}"#;
        assert_eq!(probe_info(metadata).unwrap().frame_bytes().unwrap(), 512);
        let mut burst = Stamps::default();
        let mut diagnostic = vec![b'x'; 70_000];
        burst.consume_lines(&mut diagnostic, info).unwrap();
        diagnostic.extend_from_slice(b"\n[Parsed_showinfo_2 @ 0x1] config in time_base: 1/1000\n");
        burst.consume_lines(&mut diagnostic, info).unwrap();
        assert!(diagnostic.is_empty());
        let mut lines: Vec<u8> = (0..20).flat_map(|n| format!("[Parsed_showinfo_2 @ 0x1] n: {n} pts: {n} fmt:rgba s:16x8\n").into_bytes()).collect();
        burst.consume_lines(&mut lines, info).unwrap();
        assert_eq!(burst.queue.len(), 8);
        for expected in 0..20 {
            assert_eq!(burst.queue.pop_front().unwrap().sequence, expected);
            burst.consume_lines(&mut lines, info).unwrap();
        }
        assert!(lines.is_empty());
        assert!(probe_info(br#"{"streams":[{"width":16,"height":8}]}"#).is_err());
    }
}
