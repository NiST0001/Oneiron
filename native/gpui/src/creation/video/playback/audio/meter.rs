//! SDL queues ahead of playback. Release each short window at its end PTS,
//! retaining the highest sample per channel until the next video frame.
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Peak([u16; 2]);

impl Peak {
    fn include(&mut self, left: u16, right: u16) {
        self.0[0] = self.0[0].max(left);
        self.0[1] = self.0[1].max(right);
    }

    pub(super) fn levels(self) -> [f32; 2] {
        self.0.map(|n| n as f32 / 32768.)
    }
}

#[derive(Default)]
pub(super) struct Meter(VecDeque<(f64, Peak)>);

impl Meter {
    pub(super) fn queue(
        &mut self,
        pcm: &[u8],
        mut offset: u64,
        window: usize,
        time: impl Fn(u64) -> f64,
    ) {
        for chunk in pcm.chunks(window) {
            let mut peak = Peak::default();
            for pair in chunk.chunks_exact(4) {
                peak.include(
                    i16::from_le_bytes([pair[0], pair[1]]).unsigned_abs(),
                    i16::from_le_bytes([pair[2], pair[3]]).unsigned_abs(),
                );
            }
            offset += chunk.len() as u64;
            self.0.push_back((time(offset), peak));
        }
    }

    pub(super) fn collect(&mut self, played: f64, frame: &mut Peak) {
        while self.0.front().is_some_and(|(end, _)| *end <= played) {
            let (_, Peak([left, right])) = self.0.pop_front().unwrap();
            frame.include(left, right);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peaks_follow_playout_and_survive_multiple_polls_between_frames() {
        let mut meter = Meter::default();
        let mut frame = Peak::default();
        let time = |bytes: u64| 5. + bytes as f64 / 192_000.;
        let mut pcm = [0; 1920 * 5];
        pcm[1918..1920].copy_from_slice(&16384_i16.to_le_bytes());
        pcm[1920..1922].copy_from_slice(&i16::MIN.to_le_bytes());
        meter.queue(&pcm, 0, 1920, time);
        meter.collect(time(1916), &mut frame);
        assert_eq!(frame.0, [0, 0]);
        meter.collect(time(1920), &mut frame);
        assert_eq!(frame.0, [0, 16384]);
        meter.collect(time(9600), &mut frame);
        assert_eq!(frame.levels(), [1., 0.5]);
        let mut frame = Peak::default();
        meter.queue(&[0, 0, 0, 32], 9600, 1920, time);
        meter.collect(time(9604), &mut frame);
        assert_eq!(frame.levels(), [0., 0.25]);
    }
}
