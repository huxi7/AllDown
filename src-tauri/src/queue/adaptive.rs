// [INPUT]: 接收吞吐观察（Load）、任务结束结果、限流信号与用户并发设置。
// [OUTPUT]: 提供 Adaptive 的有界任务并发、分片预算 fragments_per_task 及调整理由；提供 Load 观察样本。
// [POS]: 调度策略保持纯状态，下载执行与持久化由 Queue 承担。engine 按 fragments_per_task 启动分片下载。
// [PROTOCOL]: 变更时更新此头部，然后检查 CLAUDE.md

use crate::models::Settings;

// ============================================================
//  控制算法：试增爬山 + 乘性退让
//  1. 冷启动 3 个任务。窗口内平均总吞吐作为基线。
//  2. 仍有排队时试增 1 个任务。新任务开始传输后才测量试增窗口。
//  3. 增益达到门槛则保留，并以试增窗口为新基线立即继续试增。
//  4. 增益不足则退回已验证的并发。连续失败的试增加倍冷却。
//  5. 失败率上升减 1，来源限流减半。慢任务本身从不触发降低。
// ============================================================
/// 用户可设置的任务并发上限。
pub const MAX_TASKS: u32 = 8;
const START_TASKS: u32 = 3;
const WINDOW_MILLIS: i64 = 15_000;
const MIN_SAMPLES: u32 = 8;
/// 试增后等待新任务进入下载的上限。解析超时说明排队无法填满新增并发。
const ARM_TIMEOUT_MILLIS: i64 = 45_000;
const COOLDOWN_MILLIS: i64 = 60_000;
const MAX_COOLDOWN_MILLIS: i64 = 480_000;
/// 全部任务的分片连接总预算。任务越多每任务分片越少，总连接数保持有界。
const FRAGMENT_BUDGET: u32 = 32;
const MIN_FRAGMENTS: u32 = 4;
/// 实测 8 路以上分片在链路受限时无增益，只增加来源限流风险。
const MAX_FRAGMENTS: u32 = 8;

/// 一次调度观察。speed 只累计近期仍在报告进度的下载任务。
pub struct Load {
    pub speed: f64,
    pub downloading: u32,
    pub network_active: u32,
    pub queued: usize,
    pub processing: u32,
}

enum Phase {
    Measure,
    /// 已试增，等待新增任务开始传输。
    Arming {
        baseline: f64,
        since: i64,
    },
    Trial {
        baseline: f64,
    },
}

pub struct Adaptive {
    pub target: u32,
    pub reason: String,
    pub throughput: f64,
    phase: Phase,
    window_start: i64,
    speed_sum: f64,
    samples: u32,
    successes: u32,
    failures: u32,
    cooldown_until: i64,
    trial_backoff: i64,
}
impl Adaptive {
    pub fn new(settings: &Settings, now: i64) -> Self {
        Self {
            target: if settings.auto_concurrency {
                START_TASKS.min(settings.max_concurrency).max(1)
            } else {
                settings.max_concurrency
            },
            reason: "从中等并发开始，观察有效吞吐".into(),
            throughput: 0.0,
            phase: Phase::Measure,
            window_start: now,
            speed_sum: 0.0,
            samples: 0,
            successes: 0,
            failures: 0,
            cooldown_until: 0,
            trial_backoff: COOLDOWN_MILLIS,
        }
    }
    pub fn configure(&mut self, settings: &Settings, now: i64) {
        self.target = if settings.auto_concurrency {
            self.target.min(settings.max_concurrency).max(1)
        } else {
            settings.max_concurrency
        };
        self.reason = if settings.auto_concurrency {
            "按自动策略运行，遵守用户上限"
        } else {
            "按用户并发上限运行，限流时仍执行来源退避"
        }
        .into();
        self.phase = Phase::Measure;
        self.reset_window(now);
    }
    /// 每任务分片并发。总预算按目标任务数均分。
    pub fn fragments_per_task(&self) -> u32 {
        (FRAGMENT_BUDGET / self.target.max(1)).clamp(MIN_FRAGMENTS, MAX_FRAGMENTS)
    }
    pub fn finished(&mut self, success: bool) {
        if success {
            self.successes += 1;
        } else {
            self.failures += 1;
        }
    }
    pub fn throttled(&mut self, settings: &Settings, now: i64) {
        if settings.auto_concurrency {
            self.target = (self.target / 2).max(1);
        }
        self.reason = "来源返回限流，降低并发并等待来源退避".into();
        self.phase = Phase::Measure;
        self.trial_backoff = COOLDOWN_MILLIS;
        self.cooldown_until = now + COOLDOWN_MILLIS;
        self.reset_window(now);
    }
    pub fn observe(&mut self, settings: &Settings, now: i64, load: Load) {
        self.throughput = load.speed.max(0.0);
        self.target = self.target.min(settings.max_concurrency).max(1);
        if !settings.auto_concurrency {
            self.target = settings.max_concurrency;
            return;
        }
        if load.network_active == 0 {
            // 没有网络任务时无法验证试增，退回已验证并发。
            self.abandon_trial();
            self.reset_window(now);
            return;
        }
        if now < self.cooldown_until {
            // 冷却期样本属于调整前的状态，不进入下一窗口。
            self.reset_window(now);
            return;
        }
        if let Phase::Arming { baseline, since } = self.phase {
            if load.downloading >= self.target {
                self.phase = Phase::Trial { baseline };
                self.reset_window(now);
            } else if now - since >= ARM_TIMEOUT_MILLIS {
                self.abandon_trial();
                self.reason = "排队任务无法填满新增并发，保持已验证并发".into();
                self.reset_window(now);
            }
            return;
        }
        self.speed_sum += load.speed.max(0.0);
        self.samples += 1;
        if now - self.window_start < WINDOW_MILLIS || self.samples < MIN_SAMPLES {
            return;
        }
        let mean = self.speed_sum / f64::from(self.samples);
        let attempts = self.successes + self.failures;
        let failing = self.failures >= 2 && self.failures * 4 >= attempts;
        let can_grow = load.queued > 0
            && load.network_active >= self.target
            && load.processing <= 1
            && mean > 0.0
            && self.failures == 0
            && self.target < settings.max_concurrency;
        let phase = std::mem::replace(&mut self.phase, Phase::Measure);
        if failing {
            self.target = self.target.saturating_sub(1).max(1);
            self.reason = "观察窗口内失败增加，降低一个任务并发".into();
            self.cooldown_until = now + COOLDOWN_MILLIS;
        } else if let Phase::Trial { baseline } = phase {
            if mean >= baseline * gain_threshold(self.target.saturating_sub(1).max(1)) {
                self.trial_backoff = COOLDOWN_MILLIS;
                if can_grow {
                    self.grow(mean, now);
                    self.reason = "增加并发后吞吐改善，继续试增一个任务".into();
                } else {
                    self.reason = "增加并发后吞吐改善，保持当前并发继续观察".into();
                }
            } else {
                self.target = self.target.saturating_sub(1).max(1);
                self.reason = "增加并发后的吞吐改善不足，恢复较低并发".into();
                self.cooldown_until = now + self.trial_backoff;
                self.trial_backoff = (self.trial_backoff * 2).min(MAX_COOLDOWN_MILLIS);
            }
        } else if can_grow {
            self.grow(mean, now);
            self.reason = "吞吐稳定且仍有排队，试增一个任务并发".into();
        } else if load.processing > 1 {
            self.reason = "导出正在排队，暂缓增加下载并发".into();
        }
        self.reset_window(now);
    }
    fn grow(&mut self, baseline: f64, now: i64) {
        self.target += 1;
        self.phase = Phase::Arming {
            baseline,
            since: now,
        };
    }
    fn abandon_trial(&mut self) {
        if !matches!(self.phase, Phase::Measure) {
            self.target = self.target.saturating_sub(1).max(1);
            self.phase = Phase::Measure;
        }
    }
    fn reset_window(&mut self, now: i64) {
        self.window_start = now;
        self.speed_sum = 0.0;
        self.samples = 0;
        self.successes = 0;
        self.failures = 0;
    }
}

/// 从 n 个任务增至 n+1 的保留门槛。理想增益为 1/n，要求至少达到其 40%，
/// 且不低于 8%，以免测量噪声把并发逐步推高。
fn gain_threshold(previous: u32) -> f64 {
    1.0 + (0.4 / f64::from(previous.max(1))).max(0.08)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn settings() -> Settings {
        Settings {
            output_directory: "/tmp".into(),
            auto_concurrency: true,
            max_concurrency: 8,
        }
    }
    fn load(speed: f64, downloading: u32, queued: usize) -> Load {
        Load {
            speed,
            downloading,
            network_active: downloading,
            queued,
            processing: 0,
        }
    }
    /// 每秒一次观察，持续 seconds 秒，返回结束时间。
    fn run(
        adaptive: &mut Adaptive,
        settings: &Settings,
        from: i64,
        seconds: i64,
        sample: impl Fn() -> Load,
    ) -> i64 {
        let mut now = from;
        for _ in 0..seconds {
            now += 1_000;
            adaptive.observe(settings, now, sample());
        }
        now
    }

    #[test]
    fn cold_start_then_chains_trials_while_throughput_scales() {
        let settings = settings();
        let mut adaptive = Adaptive::new(&settings, 0);
        assert_eq!(adaptive.target, 3);
        let now = run(&mut adaptive, &settings, 0, 15, || load(3000.0, 3, 9));
        assert_eq!(adaptive.target, 4);
        // 新任务仍在解析，试增窗口尚未开始。
        let now = run(&mut adaptive, &settings, now, 20, || load(3000.0, 3, 9));
        assert_eq!(adaptive.target, 4);
        // 新任务开始传输且吞吐线性增长，保留并立即继续试增。
        let now = run(&mut adaptive, &settings, now, 16, || load(4000.0, 4, 9));
        assert_eq!(adaptive.target, 5);
        let _ = run(&mut adaptive, &settings, now, 16, || load(5000.0, 5, 9));
        assert_eq!(adaptive.target, 6);
    }

    #[test]
    fn saturated_link_reverts_trial_and_backs_off() {
        let settings = settings();
        let mut adaptive = Adaptive::new(&settings, 0);
        let now = run(&mut adaptive, &settings, 0, 15, || load(2000.0, 3, 9));
        assert_eq!(adaptive.target, 4);
        let now = run(&mut adaptive, &settings, now, 16, || load(2050.0, 4, 9));
        assert_eq!(adaptive.target, 3);
        // 第一次冷却 60 秒，期间不再试增。
        let now = run(&mut adaptive, &settings, now, 60, || load(2000.0, 3, 9));
        assert_eq!(adaptive.target, 3);
        let now = run(&mut adaptive, &settings, now, 16, || load(2000.0, 3, 9));
        assert_eq!(adaptive.target, 4);
        let now = run(&mut adaptive, &settings, now, 16, || load(2000.0, 4, 9));
        assert_eq!(adaptive.target, 3);
        // 第二次失败的试增冷却加倍为 120 秒。
        let now = run(&mut adaptive, &settings, now, 100, || load(2000.0, 3, 9));
        assert_eq!(adaptive.target, 3);
        let _ = run(&mut adaptive, &settings, now, 40, || load(2000.0, 3, 9));
        assert_eq!(adaptive.target, 4);
    }

    #[test]
    fn slow_tasks_never_lower_validated_concurrency() {
        let settings = settings();
        let mut adaptive = Adaptive::new(&settings, 0);
        // 吞吐骤降但没有失败，且没有排队，并发保持。
        let _ = run(&mut adaptive, &settings, 0, 120, || load(10.0, 3, 0));
        assert_eq!(adaptive.target, 3);
    }

    #[test]
    fn unfilled_trial_is_abandoned() {
        let settings = settings();
        let mut adaptive = Adaptive::new(&settings, 0);
        let now = run(&mut adaptive, &settings, 0, 15, || load(1000.0, 3, 1));
        assert_eq!(adaptive.target, 4);
        let _ = run(&mut adaptive, &settings, now, 46, || load(1000.0, 3, 0));
        assert_eq!(adaptive.target, 3);
    }

    #[test]
    fn honors_limit_and_throttles() {
        let mut settings = settings();
        settings.max_concurrency = 2;
        let mut adaptive = Adaptive::new(&settings, 0);
        assert_eq!(adaptive.target, 2);
        let now = run(&mut adaptive, &settings, 0, 30, || load(1000.0, 2, 9));
        assert_eq!(adaptive.target, 2);
        adaptive.throttled(&settings, now);
        assert_eq!(adaptive.target, 1);
        settings.auto_concurrency = false;
        adaptive.configure(&settings, now);
        assert_eq!(adaptive.target, 2);
    }

    #[test]
    fn failure_rate_and_export_backlog_prevent_growth() {
        let settings = settings();
        let mut adaptive = Adaptive::new(&settings, 0);
        let now = run(&mut adaptive, &settings, 0, 15, || Load {
            processing: 3,
            ..load(1000.0, 3, 9)
        });
        assert_eq!(adaptive.target, 3);
        adaptive.finished(false);
        adaptive.finished(false);
        let _ = run(&mut adaptive, &settings, now, 15, || load(1000.0, 3, 9));
        assert_eq!(adaptive.target, 2);
    }

    #[test]
    fn fragment_budget_bounds_total_connections() {
        let mut settings = settings();
        settings.auto_concurrency = false;
        for (tasks, fragments) in [(1, 8), (3, 8), (4, 8), (5, 6), (6, 5), (8, 4)] {
            settings.max_concurrency = tasks;
            let adaptive = Adaptive::new(&settings, 0);
            assert_eq!(adaptive.fragments_per_task(), fragments, "{tasks} tasks");
            assert!(tasks * fragments <= FRAGMENT_BUDGET.max(tasks * MIN_FRAGMENTS));
        }
    }

    #[test]
    fn gain_threshold_shrinks_with_concurrency_but_keeps_noise_floor() {
        assert!((gain_threshold(1) - 1.4).abs() < 1e-9);
        assert!((gain_threshold(2) - 1.2).abs() < 1e-9);
        assert!((gain_threshold(8) - 1.08).abs() < 1e-9);
    }
}
