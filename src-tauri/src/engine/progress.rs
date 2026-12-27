// [INPUT]: 接收各轨 yt-dlp 进度 JSON、元数据体积估计与单调时钟。
// [OUTPUT]: 提供 Meter，合并并行轨道的已下载字节、总量、平滑速度与剩余时间。
// [POS]: engine 的进度聚合器。mod.rs 每轨回调写入它，再把合并结果发给队列。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

use super::Progress;
use crate::models::TaskState;
use serde_json::Value;
use std::time::Instant;

/// 速度指数平滑的时间常数（秒）。分片下载按片突增，3 秒以上才稳定。
const SPEED_TAU: f64 = 4.0;
/// 两次速度采样的最短间隔。更短的间隔只放大分片突增的噪声。
const MIN_SAMPLE_SECONDS: f64 = 0.5;

struct Track {
    downloaded: u64,
    /// 下载器报告的总量，优先于元数据估计。
    reported_total: Option<u64>,
    estimate: Option<u64>,
    reported_speed: Option<f64>,
    done: bool,
}

pub struct Meter {
    tracks: Vec<Track>,
    last: Option<(Instant, u64)>,
    speed: Option<f64>,
}

impl Meter {
    pub fn new(estimates: Vec<Option<u64>>) -> Self {
        Self {
            tracks: estimates
                .into_iter()
                .map(|estimate| Track {
                    downloaded: 0,
                    reported_total: None,
                    estimate,
                    reported_speed: None,
                    done: false,
                })
                .collect(),
            last: None,
            speed: None,
        }
    }

    /// 记录一行 yt-dlp 进度。续传首个样本只建立基线，不计入速度。
    pub fn update(&mut self, index: usize, value: &Value, now: Instant) -> Progress {
        if let Some(track) = self.tracks.get_mut(index) {
            track.downloaded = value["downloaded_bytes"]
                .as_u64()
                .unwrap_or(track.downloaded);
            track.reported_total = value["total_bytes"]
                .as_u64()
                .or_else(|| value["total_bytes_estimate"].as_u64())
                .filter(|total| *total > 0);
            track.reported_speed = value["speed"]
                .as_f64()
                .filter(|speed| speed.is_finite() && *speed >= 0.0);
        }
        self.sample(now);
        self.progress()
    }

    /// 轨道文件已落盘。以实际字节替换估计，并停止计入该轨速度。
    pub fn complete(&mut self, index: usize, bytes: u64) {
        if let Some(track) = self.tracks.get_mut(index) {
            track.downloaded = bytes;
            track.reported_total = Some(bytes);
            track.reported_speed = None;
            track.done = true;
        }
    }

    pub fn downloaded(&self) -> u64 {
        self.tracks.iter().map(|track| track.downloaded).sum()
    }

    /// 任一轨总量未知时整体未知，不编造分母。
    pub fn total(&self) -> Option<u64> {
        self.tracks
            .iter()
            .map(|track| {
                track
                    .reported_total
                    .or(track.estimate)
                    .map(|total| total.max(track.downloaded))
            })
            .sum()
    }

    fn sample(&mut self, now: Instant) {
        let bytes = self.downloaded();
        let Some((then, previous)) = self.last else {
            self.last = Some((now, bytes));
            return;
        };
        if bytes < previous {
            // 轨道重启会回退字节计数，重新建立基线。
            self.last = Some((now, bytes));
            return;
        }
        let seconds = now.saturating_duration_since(then).as_secs_f64();
        if seconds < MIN_SAMPLE_SECONDS {
            return;
        }
        let instant = (bytes - previous) as f64 / seconds;
        let alpha = 1.0 - (-seconds / SPEED_TAU).exp();
        self.speed = Some(match self.speed {
            Some(speed) => speed + alpha * (instant - speed),
            None => instant,
        });
        self.last = Some((now, bytes));
    }

    pub fn progress(&self) -> Progress {
        let downloaded = self.downloaded();
        let total = self.total();
        // 自有样本不足一个间隔时，暂用下载器报告的速度。
        let speed = self.speed.or_else(|| {
            let reported: f64 = self
                .tracks
                .iter()
                .filter(|track| !track.done)
                .filter_map(|track| track.reported_speed)
                .sum();
            (reported > 0.0).then_some(reported)
        });
        Progress {
            state: TaskState::Downloading,
            downloaded_bytes: downloaded,
            total_bytes: total,
            speed,
            eta: total
                .zip(speed)
                .filter(|(_, speed)| *speed > 0.0)
                .map(|(total, speed)| total.saturating_sub(downloaded) as f64 / speed),
            resume_note: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Duration;

    #[test]
    fn parallel_tracks_sum_bytes_and_prefer_reported_totals() {
        let start = Instant::now();
        let mut meter = Meter::new(vec![Some(1000), Some(200)]);
        meter.update(0, &json!({"downloaded_bytes":100,"total_bytes":900}), start);
        let progress = meter.update(1, &json!({"downloaded_bytes":50}), start);
        assert_eq!(progress.downloaded_bytes, 150);
        assert_eq!(progress.total_bytes, Some(1100));
        meter.complete(1, 210);
        assert_eq!(meter.total(), Some(1110));
        assert_eq!(meter.downloaded(), 310);
    }

    #[test]
    fn unknown_track_total_keeps_aggregate_unknown() {
        let mut meter = Meter::new(vec![Some(1000), None]);
        let progress = meter.update(0, &json!({"downloaded_bytes":10}), Instant::now());
        assert_eq!(progress.total_bytes, None);
        assert_eq!(progress.eta, None);
        let progress = meter.update(
            1,
            &json!({"downloaded_bytes":10,"total_bytes_estimate":90}),
            Instant::now(),
        );
        assert_eq!(progress.total_bytes, Some(1090));
    }

    #[test]
    fn resumed_bytes_are_not_counted_as_speed() {
        let start = Instant::now();
        let mut meter = Meter::new(vec![Some(10_000_000)]);
        // 续传从 5 MB 开始，下载器报告的平均速度仅作冷启动值。
        let first = meter.update(
            0,
            &json!({"downloaded_bytes":5_000_000,"speed":1000.0}),
            start,
        );
        assert_eq!(first.speed, Some(1000.0));
        let next = meter.update(
            0,
            &json!({"downloaded_bytes":5_100_000,"speed":1000.0}),
            start + Duration::from_secs(1),
        );
        assert_eq!(next.speed, Some(100_000.0));
        assert_eq!(next.eta, Some(49.0));
    }

    #[test]
    fn speed_is_smoothed_against_fragment_bursts() {
        let start = Instant::now();
        let mut meter = Meter::new(vec![None]);
        meter.update(0, &json!({"downloaded_bytes":0}), start);
        meter.update(
            0,
            &json!({"downloaded_bytes":1_000_000}),
            start + Duration::from_secs(1),
        );
        // 突增后一秒无数据，平滑速度下降但不归零。
        let quiet = meter.update(
            0,
            &json!({"downloaded_bytes":1_000_000}),
            start + Duration::from_secs(2),
        );
        let speed = quiet.speed.unwrap();
        assert!(speed > 700_000.0 && speed < 1_000_000.0, "{speed}");
        // 间隔过短的样本不更新速度。
        let same = meter.update(
            0,
            &json!({"downloaded_bytes":1_500_000}),
            start + Duration::from_millis(2100),
        );
        assert_eq!(same.speed, Some(speed));
    }

    #[test]
    fn restarted_track_resets_baseline() {
        let start = Instant::now();
        let mut meter = Meter::new(vec![None]);
        meter.update(0, &json!({"downloaded_bytes":500}), start);
        meter.update(
            0,
            &json!({"downloaded_bytes":100}),
            start + Duration::from_secs(1),
        );
        let progress = meter.update(
            0,
            &json!({"downloaded_bytes":300}),
            start + Duration::from_secs(2),
        );
        assert_eq!(progress.speed, Some(200.0));
    }
}
