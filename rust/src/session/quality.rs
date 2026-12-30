use super::*;
use std::collections::VecDeque;

/// 单独计算协议心跳的往返时间，排除任务运行时间。最近 12 个样本，时间单位为微秒。
#[derive(Default)]
pub(super) struct Meter {
    samples: VecDeque<u64>,
    last: Option<Instant>,
}
#[derive(Debug, Clone)]
pub struct Quality {
    last: u64,
    mean: u64,
    jitter: u64,
    count: usize,
    age: u64,
}
impl Meter {
    pub(super) fn sample(&mut self, us: u64) {
        if !(1..=15_000_000).contains(&us) {
            return;
        }
        if self
            .last
            .is_some_and(|last| last.elapsed() > Duration::from_secs(15))
        {
            self.samples.clear()
        }
        self.last = Some(Instant::now());
        self.samples.push_back(us);
        if self.samples.len() > 12 {
            self.samples.pop_front();
        }
    }
    pub(super) fn read(&self) -> Option<Quality> {
        let last = *self.samples.back()?;
        let age = self.last?.elapsed().as_secs();
        let count = self.samples.len();
        let mean = self.samples.iter().sum::<u64>() / count as u64;
        let jitter = self
            .samples
            .iter()
            .zip(self.samples.iter().skip(1))
            .map(|(a, b)| a.abs_diff(*b))
            .sum::<u64>()
            / (count as u64 - 1).max(1);
        Some(Quality {
            last,
            mean,
            jitter,
            count,
            age,
        })
    }
}
impl Quality {
    pub(super) fn last_us(&self) -> u64 {
        self.last
    }
    fn grade(&self) -> &'static str {
        if self.age >= 10 {
            "等待心跳"
        } else if self.last > 150_000 || self.mean > 120_000 || self.jitter > 60_000 {
            "延迟高"
        } else if self.last > 50_000 || self.mean > 40_000 || self.jitter > 15_000 {
            "有波动"
        } else {
            "流畅"
        }
    }
    pub fn label(&self) -> String {
        if self.age >= 10 {
            return "等待心跳".into();
        }
        format!("{} · {} ms", self.grade(), self.last.div_ceil(1000))
    }
    pub(super) fn data(&self, paused: bool) -> Value {
        json!({"connected":true,"paused":paused,"rtt_ms":self.last as f64/1000.0,
         "mean_ms":self.mean as f64/1000.0,"jitter_ms":self.jitter as f64/1000.0,"samples":self.count,
         "age_s":self.age,"quality":self.grade()})
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rolling_rtt_and_stale_data() {
        let mut m = Meter::default();
        for time in [0, 16_000_000] {
            m.sample(time)
        }
        assert!(m.read().is_none());
        for time in [1000, 3000, 2000] {
            m.sample(time)
        }
        let result = m.read().unwrap();
        assert_eq!(
            (result.last, result.mean, result.jitter),
            (2000, 2000, 1500)
        );
        assert_eq!(result.label(), "流畅 · 2 ms");
        for _ in 0..16 {
            m.sample(160000)
        }
        assert_eq!(m.read().unwrap().count, 12);
        assert_eq!(m.read().unwrap().grade(), "延迟高");
        m.last = Some(Instant::now() - Duration::from_secs(11));
        assert_eq!(m.read().unwrap().label(), "等待心跳");
    }
}
