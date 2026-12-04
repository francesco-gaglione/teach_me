//! Backfill estimate for existing topics (§7.5).
//!
//! When a Topic was `ready` before skills existed, its skill levels are
//! estimated from existing review evidence until confirmation (§7.4) runs.

use time::OffsetDateTime;

use crate::ids::LearningRecordId;
use crate::skill::SkillLevel;

/// Window for considering an `again` vote as recent.
pub const AGAIN_WINDOW: time::Duration = time::Duration::days(30);

/// History of one learning record assigned to a skill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordHistory {
    /// How many non-undone votes other than `again` the review card got.
    pub successful_reviews: u32,
    /// When its latest non-undone `again` was.
    pub last_again_at: Option<OffsetDateTime>,
}

/// The review history of one record, as the repository reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordReviewHistory {
    pub record_id: LearningRecordId,
    pub history: RecordHistory,
}

/// Estimates a skill level from the records assigned to it and their reviews.
///
/// Rules (§7.5):
///
/// - no record → level 0;
/// - two or more records with `successful_reviews >= 1` and no `again` on
///   any record in the last 30 days (exactly 30 days still counts) → level 3;
/// - at least one record (but the level-3 conditions are not met) → level 2;
/// - never above 3.
#[must_use]
pub fn backfill_estimate(records: &[RecordHistory], now: OffsetDateTime) -> SkillLevel {
    if records.is_empty() {
        return SkillLevel::ZERO;
    }

    let mut with_reviews = 0u32;
    let mut any_again_recent = false;

    for r in records {
        if r.last_again_at.is_some_and(|at| now - at <= AGAIN_WINDOW) {
            any_again_recent = true;
        }
        if r.successful_reviews >= 1 {
            with_reviews += 1;
        }
    }

    if with_reviews >= 2 && !any_again_recent {
        return SkillLevel::new(3).expect("3 <= max level");
    }

    SkillLevel::new(2).expect("2 <= max level")
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::Duration;

    fn base_time() -> OffsetDateTime {
        OffsetDateTime::UNIX_EPOCH
    }

    #[test]
    fn empty_returns_level_0() {
        assert_eq!(backfill_estimate(&[], base_time()), SkillLevel::ZERO);
    }

    #[test]
    fn one_record_no_reviews_returns_level_2() {
        let rec = [RecordHistory {
            successful_reviews: 0,
            last_again_at: None,
        }];
        assert_eq!(
            backfill_estimate(&rec, base_time()),
            SkillLevel::new(2).unwrap()
        );
    }

    #[test]
    fn one_record_with_reviews_returns_level_2() {
        let rec = [RecordHistory {
            successful_reviews: 3,
            last_again_at: None,
        }];
        assert_eq!(
            backfill_estimate(&rec, base_time()),
            SkillLevel::new(2).unwrap()
        );
    }

    #[test]
    fn two_records_with_reviews_no_again_returns_level_3() {
        let recs = [
            RecordHistory {
                successful_reviews: 2,
                last_again_at: None,
            },
            RecordHistory {
                successful_reviews: 1,
                last_again_at: None,
            },
        ];
        assert_eq!(
            backfill_estimate(&recs, base_time()),
            SkillLevel::new(3).unwrap()
        );
    }

    #[test]
    fn two_with_reviews_but_one_again_10_days_ago_returns_level_2() {
        let now = base_time();
        let recs = [
            RecordHistory {
                successful_reviews: 2,
                last_again_at: Some(now - Duration::days(10)),
            },
            RecordHistory {
                successful_reviews: 1,
                last_again_at: None,
            },
        ];
        assert_eq!(backfill_estimate(&recs, now), SkillLevel::new(2).unwrap());
    }

    #[test]
    fn again_31_days_ago_allows_level_3() {
        let now = base_time();
        let recs = [
            RecordHistory {
                successful_reviews: 2,
                last_again_at: Some(now - Duration::days(31)),
            },
            RecordHistory {
                successful_reviews: 1,
                last_again_at: None,
            },
        ];
        assert_eq!(backfill_estimate(&recs, now), SkillLevel::new(3).unwrap());
    }

    #[test]
    fn again_exactly_30_days_ago_blocks_level_3() {
        let now = base_time();
        let recs = [
            RecordHistory {
                successful_reviews: 2,
                last_again_at: Some(now - Duration::days(30)),
            },
            RecordHistory {
                successful_reviews: 1,
                last_again_at: None,
            },
        ];
        assert_eq!(backfill_estimate(&recs, now), SkillLevel::new(2).unwrap());
    }

    #[test]
    fn three_records_but_only_one_with_reviews_returns_level_2() {
        let recs = [
            RecordHistory {
                successful_reviews: 3,
                last_again_at: None,
            },
            RecordHistory {
                successful_reviews: 0,
                last_again_at: None,
            },
            RecordHistory {
                successful_reviews: 0,
                last_again_at: None,
            },
        ];
        assert_eq!(
            backfill_estimate(&recs, base_time()),
            SkillLevel::new(2).unwrap()
        );
    }

    #[test]
    fn again_on_record_without_reviews_blocks_level_3() {
        let now = base_time();
        let recs = [
            RecordHistory {
                successful_reviews: 2,
                last_again_at: None,
            },
            RecordHistory {
                successful_reviews: 0,
                last_again_at: Some(now - Duration::days(10)),
            },
        ];
        assert_eq!(backfill_estimate(&recs, now), SkillLevel::new(2).unwrap());
    }
}
