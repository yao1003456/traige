use std::cmp::Ordering;
use std::collections::HashMap;

use crate::analysis::phash::hamming_distance;
use crate::models::{compute_burst_id, BurstGroup};

pub const BURST_MAX_GAP_MS: i64 = 2000;
pub const BURST_MAX_PREV_HAMMING: u32 = 12;
pub const BURST_MAX_ANCHOR_HAMMING: u32 = 18;

#[derive(Debug, Clone, PartialEq)]
pub struct BurstCandidate {
    pub photo_id: String,
    pub file_name: String,
    pub capture_time_ms: Option<i64>,
    pub phash: Option<u64>,
    pub sharpness_score: Option<f64>,
    pub highlight_clipping_pct: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BurstAssignment {
    pub photo_id: String,
    pub burst_group_id: String,
    pub burst_rank: u32,
    pub is_burst_representative: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BurstGroupingOutput {
    pub burst_groups: Vec<BurstGroup>,
    pub assignments: Vec<BurstAssignment>,
}

impl BurstGroupingOutput {
    pub fn assignments_by_photo_id(&self) -> HashMap<String, &BurstAssignment> {
        self.assignments
            .iter()
            .map(|assignment| (assignment.photo_id.clone(), assignment))
            .collect()
    }
}

#[derive(Debug, Clone)]
struct EligibleItem<'a> {
    candidate: &'a BurstCandidate,
    capture_time_ms: i64,
    phash: u64,
}

/// Group consecutive frames into burst stacks using capture timestamp proximity
/// and 64-bit dHash Hamming distance, then rank members within each burst.
pub fn group_bursts(items: &[BurstCandidate]) -> BurstGroupingOutput {
    let mut eligible: Vec<EligibleItem<'_>> = items
        .iter()
        .filter_map(|candidate| match (candidate.capture_time_ms, candidate.phash) {
            (Some(capture_time_ms), Some(phash)) => Some(EligibleItem {
                candidate,
                capture_time_ms,
                phash,
            }),
            _ => None,
        })
        .collect();

    eligible.sort_by(|a, b| {
        a.capture_time_ms
            .cmp(&b.capture_time_ms)
            .then_with(|| a.candidate.file_name.cmp(&b.candidate.file_name))
            .then_with(|| a.candidate.photo_id.cmp(&b.candidate.photo_id))
    });

    let mut output = BurstGroupingOutput::default();
    if eligible.len() < 2 {
        return output;
    }

    let mut cluster: Vec<EligibleItem<'_>> = Vec::new();
    for item in eligible {
        if let (Some(anchor), Some(prev)) = (cluster.first(), cluster.last()) {
            let gap_ms = item.capture_time_ms.saturating_sub(prev.capture_time_ms);
            let dist_prev = hamming_distance(prev.phash, item.phash);
            let dist_anchor = hamming_distance(anchor.phash, item.phash);

            if gap_ms <= BURST_MAX_GAP_MS
                && dist_prev <= BURST_MAX_PREV_HAMMING
                && dist_anchor <= BURST_MAX_ANCHOR_HAMMING
            {
                cluster.push(item);
                continue;
            }

            finalize_cluster(&cluster, &mut output);
            cluster.clear();
        }
        cluster.push(item);
    }

    finalize_cluster(&cluster, &mut output);
    output
}

fn finalize_cluster(cluster: &[EligibleItem<'_>], output: &mut BurstGroupingOutput) {
    if cluster.len() < 2 {
        return;
    }

    let photo_ids: Vec<String> = cluster
        .iter()
        .map(|item| item.candidate.photo_id.clone())
        .collect();
    let group_id = compute_burst_id(&photo_ids);
    let start_time_ms = cluster.first().map(|item| item.capture_time_ms);
    let end_time_ms = cluster.last().map(|item| item.capture_time_ms);

    let mut ranked: Vec<&EligibleItem<'_>> = cluster.iter().collect();
    ranked.sort_by(|a, b| compare_rank(a, b));

    let representative_photo_id = ranked[0].candidate.photo_id.clone();

    output.burst_groups.push(BurstGroup {
        id: group_id.clone(),
        representative_photo_id: representative_photo_id.clone(),
        photo_ids,
        count: cluster.len(),
        start_time_ms,
        end_time_ms,
        best_sharpness_photo_id: Some(representative_photo_id),
    });

    for (idx, item) in ranked.iter().enumerate() {
        output.assignments.push(BurstAssignment {
            photo_id: item.candidate.photo_id.clone(),
            burst_group_id: group_id.clone(),
            burst_rank: (idx + 1) as u32,
            is_burst_representative: idx == 0,
        });
    }
}

fn compare_rank(a: &EligibleItem<'_>, b: &EligibleItem<'_>) -> Ordering {
    cmp_opt_f64_desc(a.candidate.sharpness_score, b.candidate.sharpness_score)
        .then_with(|| {
            cmp_opt_f64_asc(
                a.candidate.highlight_clipping_pct,
                b.candidate.highlight_clipping_pct,
            )
        })
        .then_with(|| a.capture_time_ms.cmp(&b.capture_time_ms))
        .then_with(|| a.candidate.photo_id.cmp(&b.candidate.photo_id))
}

fn finite_opt(val: Option<f64>) -> Option<f64> {
    val.filter(|v| v.is_finite())
}

fn cmp_opt_f64_desc(a: Option<f64>, b: Option<f64>) -> Ordering {
    match (finite_opt(a), finite_opt(b)) {
        (Some(av), Some(bv)) => bv.total_cmp(&av),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn cmp_opt_f64_asc(a: Option<f64>, b: Option<f64>) -> Ordering {
    match (finite_opt(a), finite_opt(b)) {
        (Some(av), Some(bv)) => av.total_cmp(&bv),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::metrics::compute_metrics;
    use crate::analysis::phash::parse_phash_hex;
    use crate::test_fixtures::write_burst_sequence_fixture;
    use tempfile::tempdir;

    #[test]
    fn groups_three_400ms_frames_and_excludes_five_second_singleton() {
        let dir = tempdir().expect("tempdir");
        let fixture = write_burst_sequence_fixture(dir.path()).expect("burst fixture");

        let mut candidates = Vec::new();
        let timestamps = [1_749_983_400_000i64, 1_749_983_400_400, 1_749_983_400_800];
        for (idx, path) in fixture.burst_files.iter().enumerate() {
            let rgb = image::open(path).expect("decode burst frame").to_rgb8();
            let metrics = compute_metrics(&rgb);
            let file_name = path.file_name().unwrap().to_string_lossy().into_owned();
            candidates.push(BurstCandidate {
                photo_id: format!("burst_{idx}"),
                file_name,
                capture_time_ms: Some(timestamps[idx]),
                phash: parse_phash_hex(&metrics.phash_hex),
                sharpness_score: Some(metrics.sharpness_score),
                highlight_clipping_pct: Some(metrics.highlight_clipping_pct),
            });
        }

        let singleton_rgb = image::open(&fixture.singleton_file)
            .expect("decode singleton")
            .to_rgb8();
        let singleton_metrics = compute_metrics(&singleton_rgb);
        candidates.push(BurstCandidate {
            photo_id: "singleton_3".to_string(),
            file_name: "SINGLETON_004.JPG".to_string(),
            capture_time_ms: Some(1_749_983_405_000),
            phash: parse_phash_hex(&singleton_metrics.phash_hex),
            sharpness_score: Some(singleton_metrics.sharpness_score),
            highlight_clipping_pct: Some(singleton_metrics.highlight_clipping_pct),
        });

        // Missing timestamp and missing pHash items must be excluded cleanly.
        candidates.push(BurstCandidate {
            photo_id: "missing_ts".to_string(),
            file_name: "NO_TS.JPG".to_string(),
            capture_time_ms: None,
            phash: candidates[0].phash,
            sharpness_score: Some(9999.0),
            highlight_clipping_pct: Some(0.0),
        });
        candidates.push(BurstCandidate {
            photo_id: "missing_phash".to_string(),
            file_name: "NO_HASH.JPG".to_string(),
            capture_time_ms: Some(1_749_983_400_200),
            phash: None,
            sharpness_score: Some(9999.0),
            highlight_clipping_pct: Some(0.0),
        });

        // Reverse order before grouping to verify sorting determinism.
        candidates.reverse();

        let output = group_bursts(&candidates);
        assert_eq!(output.burst_groups.len(), 1);
        assert_eq!(output.assignments.len(), 3);

        let group = &output.burst_groups[0];
        assert_eq!(group.count, 3);
        assert_eq!(
            group.photo_ids,
            vec!["burst_0", "burst_1", "burst_2"]
                .into_iter()
                .map(String::from)
                .collect::<Vec<_>>()
        );
        assert_eq!(group.id, compute_burst_id(&group.photo_ids));
        assert_eq!(group.representative_photo_id, "burst_1");
        assert_eq!(group.best_sharpness_photo_id.as_deref(), Some("burst_1"));
        assert_eq!(group.start_time_ms, Some(1_749_983_400_000));
        assert_eq!(group.end_time_ms, Some(1_749_983_400_800));

        let by_id = output.assignments_by_photo_id();
        assert_eq!(by_id["burst_1"].burst_rank, 1);
        assert!(by_id["burst_1"].is_burst_representative);
        assert!(!by_id["burst_0"].is_burst_representative);
        assert!(!by_id["burst_2"].is_burst_representative);
        assert!(!by_id.contains_key("singleton_3"));
        assert!(!by_id.contains_key("missing_ts"));
        assert!(!by_id.contains_key("missing_phash"));
    }

    #[test]
    fn tie_breaking_uses_clipping_then_time_then_id_and_nulls_last() {
        let base_hash = 0x0f0f_0f0f_0f0f_0f0f_u64;
        let items = vec![
            BurstCandidate {
                photo_id: "p_null".into(),
                file_name: "A.JPG".into(),
                capture_time_ms: Some(1000),
                phash: Some(base_hash),
                sharpness_score: None,
                highlight_clipping_pct: Some(0.0),
            },
            BurstCandidate {
                photo_id: "p_high_clip".into(),
                file_name: "B.JPG".into(),
                capture_time_ms: Some(1200),
                phash: Some(base_hash),
                sharpness_score: Some(50.0),
                highlight_clipping_pct: Some(12.0),
            },
            BurstCandidate {
                photo_id: "p_low_clip".into(),
                file_name: "C.JPG".into(),
                capture_time_ms: Some(1400),
                phash: Some(base_hash),
                sharpness_score: Some(50.0),
                highlight_clipping_pct: Some(1.0),
            },
        ];

        let out = group_bursts(&items);
        assert_eq!(out.burst_groups.len(), 1);
        let group = &out.burst_groups[0];
        assert_eq!(group.representative_photo_id, "p_low_clip");
        let by_id = out.assignments_by_photo_id();
        assert_eq!(by_id["p_low_clip"].burst_rank, 1);
        assert_eq!(by_id["p_high_clip"].burst_rank, 2);
        assert_eq!(by_id["p_null"].burst_rank, 3);
    }

    #[test]
    fn splits_burst_when_anchor_hamming_exceeds_limit_even_if_step_is_small() {
        // Each step differs by 10 bits (<= 12), but step 0 -> step 2 differs by 20 bits (> 18).
        let h0: u64 = 0;
        let h1: u64 = 0b11_1111_1111; // 10 bits from h0
        let h2: u64 = 0b1111_1111_1111_1111_1111; // 10 bits from h1, 20 bits from h0
        let h3: u64 = h2; // 0 bits from h2

        let items = vec![
            BurstCandidate {
                photo_id: "f0".into(),
                file_name: "F0.JPG".into(),
                capture_time_ms: Some(1000),
                phash: Some(h0),
                sharpness_score: Some(10.0),
                highlight_clipping_pct: Some(0.0),
            },
            BurstCandidate {
                photo_id: "f1".into(),
                file_name: "F1.JPG".into(),
                capture_time_ms: Some(1300),
                phash: Some(h1),
                sharpness_score: Some(20.0),
                highlight_clipping_pct: Some(0.0),
            },
            BurstCandidate {
                photo_id: "f2".into(),
                file_name: "F2.JPG".into(),
                capture_time_ms: Some(1600),
                phash: Some(h2),
                sharpness_score: Some(30.0),
                highlight_clipping_pct: Some(0.0),
            },
            BurstCandidate {
                photo_id: "f3".into(),
                file_name: "F3.JPG".into(),
                capture_time_ms: Some(1900),
                phash: Some(h3),
                sharpness_score: Some(40.0),
                highlight_clipping_pct: Some(0.0),
            },
        ];

        let out = group_bursts(&items);
        assert_eq!(out.burst_groups.len(), 2);
        assert_eq!(out.burst_groups[0].photo_ids, vec!["f0", "f1"]);
        assert_eq!(out.burst_groups[1].photo_ids, vec!["f2", "f3"]);
    }
}
