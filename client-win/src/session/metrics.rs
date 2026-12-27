//! Percentiles for the headless session report.

pub(crate) fn percentile(values: impl IntoIterator<Item = f64>, percent: f64) -> Option<f64> {
    let mut values: Vec<_> = values.into_iter().filter(|v| v.is_finite()).collect();
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let index = ((percent * values.len() as f64).ceil() as usize)
        .saturating_sub(1)
        .min(values.len() - 1);
    Some(values[index])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_are_nearest_rank_and_empty_is_unmeasurable() {
        assert_eq!(percentile([], 0.5), None);
        assert_eq!(percentile([40., 10., 30., 20.], 0.5), Some(20.));
        assert_eq!(percentile([40., 10., 30., 20.], 0.95), Some(40.));
    }
}
