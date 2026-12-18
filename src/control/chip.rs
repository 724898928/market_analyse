use serde::Serialize;

use crate::model::KlineBar;

pub const DEFAULT_BINS: usize = 160;
const FLOAT_DAYS: f64 = 20.0;

#[derive(Debug, Clone, Serialize)]
pub struct ChipFrame {
    pub chips: Vec<f64>,
    pub profit_ratio: f64,
    pub avg_cost: f64,
    pub cost_low: f64,
    pub cost_high: f64,
    pub current_price: f64,
    pub avg_price: f64,
    pub support: Option<f64>,
    pub resistance: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChipDistribution {
    pub prices: Vec<f64>,
    pub frames: Vec<ChipFrame>,
}

fn support_resistance(
    chips: &[f64],
    prices: &[f64],
    current_price: f64,
) -> (Option<f64>, Option<f64>) {
    let n = chips.len();
    if n == 0 || prices.len() != n {
        return (None, None);
    }
    let step = if n > 1 {
        (prices[n - 1] - prices[0]) / (n - 1) as f64
    } else {
        0.0
    };
    let margin = (step * 2.0).max(current_price * 0.005);

    let half_window = 3usize;
    let mut smoothed = Vec::with_capacity(n);
    for index in 0..n {
        let start = index.saturating_sub(half_window);
        let end = (index + half_window + 1).min(n);
        let sum: f64 = chips[start..end].iter().sum();
        smoothed.push(sum / (end - start) as f64);
    }

    let mut support_index = None;
    let mut resistance_index = None;
    for index in 0..n {
        if smoothed[index] <= 0.0 {
            continue;
        }
        let price = prices[index];
        if price <= current_price - margin {
            if support_index.map_or(true, |best| smoothed[index] > smoothed[best]) {
                support_index = Some(index);
            }
        } else if price >= current_price + margin {
            if resistance_index.map_or(true, |best| smoothed[index] > smoothed[best]) {
                resistance_index = Some(index);
            }
        }
    }
    (
        support_index.map(|index| prices[index]),
        resistance_index.map(|index| prices[index]),
    )
}

fn bar_avg_price(bar: &KlineBar) -> f64 {
    let typical = (bar.open + bar.close + bar.high + bar.low) / 4.0;
    if bar.amount.is_finite() && bar.amount > 0.0 && bar.volume.is_finite() && bar.volume > 0.0 {
        let raw = bar.amount / bar.volume;
        for candidate in [raw, raw / 100.0] {
            if candidate.is_finite() && candidate >= bar.low && candidate <= bar.high {
                return candidate;
            }
        }
    }
    if typical.is_finite() {
        typical.clamp(bar.low, bar.high)
    } else {
        bar.close
    }
}

fn frame_metrics(chips: &[f64], prices: &[f64], current_price: f64, avg_price: f64) -> ChipFrame {
    let total: f64 = chips.iter().sum();
    if !total.is_finite() || total <= 0.0 {
        return ChipFrame {
            chips: chips.to_vec(),
            profit_ratio: 0.0,
            avg_cost: current_price,
            cost_low: current_price,
            cost_high: current_price,
            current_price,
            avg_price,
            support: None,
            resistance: None,
        };
    }
    let mut profit_volume = 0.0;
    let mut weighted_cost = 0.0;
    let mut cumulative = 0.0;
    let mut cost_low = prices[0];
    let mut cost_high = prices[prices.len() - 1];
    let mut low_found = false;
    let mut high_found = false;
    for (&volume, &price) in chips.iter().zip(prices) {
        weighted_cost += price * volume;
        if price <= current_price {
            profit_volume += volume;
        }
        cumulative += volume;
        let ratio = cumulative / total;
        if !low_found && ratio >= 0.05 {
            cost_low = price;
            low_found = true;
        }
        if !high_found && ratio >= 0.95 {
            cost_high = price;
            high_found = true;
        }
    }
    let (support, resistance) = support_resistance(chips, prices, current_price);
    ChipFrame {
        chips: chips.to_vec(),
        profit_ratio: (profit_volume / total).clamp(0.0, 1.0),
        avg_cost: weighted_cost / total,
        cost_low,
        cost_high,
        current_price,
        avg_price,
        support,
        resistance,
    }
}

pub fn chip_distribution(bars: &[KlineBar], bins: usize) -> Option<ChipDistribution> {
    if bars.is_empty() || bins < 2 {
        return None;
    }
    if !bars.last()?.close.is_finite() || bars.last()?.close <= 0.0 {
        return None;
    }

    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    for bar in bars {
        if !bar.low.is_finite() || !bar.high.is_finite() || bar.low <= 0.0 || bar.high <= 0.0 {
            continue;
        }
        low = low.min(bar.low);
        high = high.max(bar.high);
    }
    if !low.is_finite() || !high.is_finite() || high < low {
        return None;
    }
    if (high - low).abs() < f64::EPSILON {
        low *= 0.99;
        high *= 1.01;
    }
    let pad = (high - low) * 0.01;
    let low = low - pad;
    let high = high + pad;
    let step = (high - low) / bins as f64;
    if step <= 0.0 || !step.is_finite() {
        return None;
    }

    let prices: Vec<f64> = (0..bins)
        .map(|index| low + (index as f64 + 0.5) * step)
        .collect();

    let volume_sum: f64 = bars
        .iter()
        .filter(|bar| bar.volume.is_finite() && bar.volume > 0.0)
        .map(|bar| bar.volume)
        .sum();
    let float_volume = (volume_sum / bars.len() as f64 * FLOAT_DAYS).max(1.0);

    let mut chips = vec![0.0_f64; bins];
    let mut frames = Vec::with_capacity(bars.len());
    for bar in bars {
        let volume = bar.volume;
        if volume.is_finite() && volume > 0.0 {
            let turnover = (volume / float_volume).clamp(0.0, 0.95);
            if turnover > 0.0 {
                let keep = 1.0 - turnover;
                for chip in chips.iter_mut() {
                    *chip *= keep;
                }
            }

            let bar_low = bar.low.max(low);
            let bar_high = bar.high.min(high);
            if bar_high >= bar_low {
                let peak =
                    ((bar.open + bar.close + bar.high + bar.low) / 4.0).clamp(bar_low, bar_high);
                let left = (peak - bar_low).max(0.0);
                let right = (bar_high - peak).max(0.0);

                let first =
                    (((bar_low - low) / step).floor() as isize).clamp(0, bins as isize - 1) as usize;
                let last = (((bar_high - low) / step).floor() as isize)
                    .clamp(0, bins as isize - 1) as usize;

                let mut weights = Vec::with_capacity(last - first + 1);
                let mut weight_sum = 0.0;
                for index in first..=last {
                    let price = prices[index];
                    let weight = if price <= peak {
                        if left > 0.0 {
                            (price - bar_low) / left
                        } else {
                            1.0
                        }
                    } else if right > 0.0 {
                        (bar_high - price) / right
                    } else {
                        1.0
                    };
                    let weight = weight.max(0.0) + 0.05;
                    weights.push(weight);
                    weight_sum += weight;
                }
                for (offset, weight) in weights.into_iter().enumerate() {
                    chips[first + offset] += volume * weight / weight_sum;
                }
            }
        }
        frames.push(frame_metrics(
            &chips,
            &prices,
            bar.close,
            bar_avg_price(bar),
        ));
    }

    if frames.is_empty() {
        return None;
    }

    Some(ChipDistribution { prices, frames })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bars_with_close(closes: &[f64]) -> Vec<KlineBar> {
        closes
            .iter()
            .enumerate()
            .map(|(index, close)| KlineBar {
                time_ms: index as i64 * 86_400_000,
                label: format!("2026-01-{:02}", index + 1),
                open: *close,
                high: close + 0.3,
                low: close - 0.3,
                close: *close,
                volume: 1000.0,
                amount: 0.0,
            })
            .collect()
    }

    #[test]
    fn returns_none_for_empty_or_invalid_input() {
        assert!(chip_distribution(&[], DEFAULT_BINS).is_none());
        assert!(chip_distribution(&bars_with_close(&[10.0]), 1).is_none());
    }

    #[test]
    fn prices_sorted_and_frames_match_bars() {
        let closes: Vec<f64> = (0..40).map(|index| 10.0 + index as f64 * 0.1).collect();
        let bars = bars_with_close(&closes);
        let chip = chip_distribution(&bars, DEFAULT_BINS).unwrap();
        assert_eq!(chip.prices.len(), DEFAULT_BINS);
        assert_eq!(chip.frames.len(), bars.len());
        assert!(chip.prices.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(chip.frames.iter().all(|frame| frame.chips.len() == DEFAULT_BINS));
        assert!(chip.frames.iter().all(|frame| frame.chips.iter().all(|value| *value >= 0.0)));
        assert!(chip.frames.iter().all(|frame| frame.chips.iter().all(|value| value.is_finite())));
    }

    #[test]
    fn frames_evolve_over_time() {
        let closes: Vec<f64> = (0..30).map(|index| 10.0 + index as f64 * 0.2).collect();
        let chip = chip_distribution(&bars_with_close(&closes), DEFAULT_BINS).unwrap();
        let first = &chip.frames[0].chips;
        let last = &chip.frames[chip.frames.len() - 1].chips;
        assert!(first != last);
        assert!(first.iter().sum::<f64>() < last.iter().sum::<f64>());
        for (index, frame) in chip.frames.iter().enumerate() {
            assert_eq!(frame.current_price, closes[index]);
        }
    }

    #[test]
    fn rising_prices_yield_high_profit_ratio() {
        let closes: Vec<f64> = (0..60).map(|index| 10.0 + index as f64 * 0.1).collect();
        let chip = chip_distribution(&bars_with_close(&closes), DEFAULT_BINS).unwrap();
        let last = chip.frames.last().unwrap();
        assert!(last.current_price > 15.0);
        assert!(last.profit_ratio > 0.6);
        assert!(last.avg_cost >= 9.0 && last.avg_cost <= last.current_price);
        assert!(last.cost_low <= last.cost_high);
        assert!(last.chips.iter().sum::<f64>() > 0.0);
    }

    #[test]
    fn falling_prices_yield_low_profit_ratio() {
        let closes: Vec<f64> = (0..60).map(|index| 20.0 - index as f64 * 0.1).collect();
        let chip = chip_distribution(&bars_with_close(&closes), DEFAULT_BINS).unwrap();
        let last = chip.frames.last().unwrap();
        assert!(last.current_price < 15.0);
        assert!(last.profit_ratio < 0.5);
    }

    #[test]
    fn support_resistance_find_dominant_peaks() {
        let prices: Vec<f64> = (0..40).map(|index| 10.0 + index as f64).collect();
        let mut chips = vec![0.0_f64; prices.len()];
        chips[5] = 100.0;
        chips[30] = 80.0;
        let (support, resistance) = support_resistance(&chips, &prices, 25.0);
        let support = support.unwrap();
        let resistance = resistance.unwrap();
        assert!((12.0..=15.0).contains(&support));
        assert!((37.0..=40.0).contains(&resistance));
        assert!(support < 25.0 && resistance > 25.0);
    }

    #[test]
    fn bar_avg_price_handles_volume_units_and_fallback() {
        let mut bar = KlineBar {
            time_ms: 0,
            label: String::new(),
            open: 10.0,
            high: 10.1,
            low: 9.9,
            close: 10.0,
            volume: 100.0,
            amount: 100_000.0,
        };
        assert!((bar_avg_price(&bar) - 10.0).abs() < 1e-9);
        bar.amount = 1_000.0;
        assert!((bar_avg_price(&bar) - 10.0).abs() < 1e-9);
        bar.amount = 0.0;
        assert!((bar_avg_price(&bar) - 10.0).abs() < 1e-9);
    }

    #[test]
    fn support_resistance_absent_when_no_chips_on_side() {
        let prices: Vec<f64> = (0..40).map(|index| 10.0 + index as f64).collect();
        let mut chips = vec![0.0_f64; prices.len()];
        chips[30] = 80.0;
        let (support, resistance) = support_resistance(&chips, &prices, 25.0);
        assert_eq!(support, None);
        assert!(resistance.is_some());
    }
}
