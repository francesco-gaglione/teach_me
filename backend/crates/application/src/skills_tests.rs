use std::sync::Arc;

use domain::{
    BranchDraft, BranchStatus, SkillDraft, SkillKey, SkillLevel, SkillRepository, SkillStatus,
    SkillStructure, SkillTree, SkillsStamps, SkillsState, TargetLevel, Topic, TopicCompletion,
    TopicEventPayload, TopicId, TopicMode, TopicRepository, TopicTitle, UserId,
};
use time::macros::datetime;

use crate::error::{AppError, ConflictReason};
use crate::fakes::{MemRepo, RecordingEvents, SeqIds, TestClock};
use crate::skills::{FinalAssessmentStatus, MapStatus};
use crate::{RawLevel, SkillService, TopicService, UpdateTopic};

const USER: UserId = UserId::OWNER;

struct Fixture {
    repo: Arc<MemRepo>,
    events: Arc<RecordingEvents>,
    skills: SkillService,
    topics: TopicService,
    topic: TopicId,
    clock: Arc<TestClock>,
}

async fn fixture() -> Fixture {
    let repo = Arc::new(MemRepo::default());
    let events = Arc::new(RecordingEvents::default());
    let clock = Arc::new(TestClock::new(datetime!(2026-11-08 10:00:00 UTC)));
    let ids = Arc::new(SeqIds::default());
    let topics = TopicService::new(
        repo.clone(),
        repo.clone(),
        repo.clone(),
        clock.clone(),
        ids.clone(),
        events.clone(),
    );
    let folders = crate::FolderService::new(
        repo.clone(),
        repo.clone(),
        events.clone(),
        clock.clone(),
        ids,
    );
    let folder = folders.create(USER, Some("F")).await.unwrap().folder;
    let topic = topics
        .create(USER, folder.id, Some("Rust"))
        .await
        .unwrap()
        .id;
    let skills = SkillService::new(repo.clone(), repo.clone(), events.clone(), clock.clone())
        .with_assessments(repo.clone());
    Fixture {
        repo,
        events,
        skills,
        topics,
        topic,
        clock,
    }
}

fn draft(key: &str) -> SkillDraft {
    SkillDraft {
        key: key.into(),
        name: format!("Skill {key}"),
        description: "d".into(),
    }
}

fn flat_tree() -> SkillTree {
    let title = TopicTitle::parse("Rust").unwrap();
    SkillTree::flat(&title, ["a", "b", "c", "d"].map(draft).to_vec()).unwrap()
}

fn level(n: u8) -> SkillLevel {
    SkillLevel::new(n).unwrap()
}

impl Fixture {
    async fn store(&self, tree: &SkillTree, state: SkillsState) {
        self.repo
            .replace_tree(USER, self.topic, tree.branches())
            .await
            .unwrap();
        self.set_state(state).await;
    }

    /// Writes the state the way the flows would, with a version and the
    /// timestamps that go with it.
    async fn set_state(&self, state: SkillsState) {
        let at = datetime!(2026-11-08 10:00:00 UTC);
        let stamps = SkillsStamps {
            version: matches!(state, SkillsState::Proposed | SkillsState::Confirmed).then_some(1),
            proposed_at: matches!(state, SkillsState::Proposed | SkillsState::Confirmed)
                .then_some(at),
            confirmed_at: (state == SkillsState::Confirmed).then_some(at),
        };
        let from = self.topic().await.skills_state;
        assert!(
            self.repo
                .transition_skills_state(USER, self.topic, from, state, stamps, at)
                .await
                .unwrap()
        );
    }

    async fn set_level(&self, key: &str, n: u8) {
        let mut branches = self.repo.branches(USER, self.topic).await.unwrap();
        let skill = branches
            .iter_mut()
            .flat_map(|b| b.skills.iter_mut())
            .find(|s| s.key.as_str() == key)
            .unwrap();
        skill.level = level(n);
        let copy = skill.clone();
        self.repo
            .update_skill(USER, self.topic, &copy)
            .await
            .unwrap();
    }

    async fn topic(&self) -> Topic {
        self.topics.get(USER, self.topic).await.unwrap()
    }
}

#[tokio::test]
async fn a_topic_without_decomposition_reads_as_generating_and_stays_untouched() {
    let f = fixture().await;
    let map = f.skills.map(USER, f.topic).await.unwrap();
    assert_eq!(map.status, MapStatus::Generating);
    assert_eq!(map.version, None);
    assert_eq!(map.branches.len(), 0);
    assert_eq!(map.final_assessment, FinalAssessmentStatus::Locked);
    // A read: it never moves the decomposition state on its own.
    assert_eq!(f.topic().await.skills_state, SkillsState::None);
}

#[tokio::test]
async fn the_map_carries_percent_average_and_weakest_skill() {
    let f = fixture().await;
    f.store(&flat_tree(), SkillsState::Proposed).await;
    f.set_level("a", 4).await;
    f.set_level("b", 2).await;
    f.set_level("c", 2).await;
    f.set_level("d", 5).await; // above a target of 4: capped at 100%
    let map = f.skills.map(USER, f.topic).await.unwrap();
    assert_eq!((map.status, map.version), (MapStatus::Proposed, Some(1)));
    assert_eq!(map.structure, SkillStructure::Flat);
    assert_eq!(map.target_level, TargetLevel::Four);
    assert_eq!(map.completion, TopicCompletion::InProgress);
    let branch = &map.branches[0];
    assert_eq!(branch.key.as_str(), "main");
    let percents: Vec<u8> = branch.skills.iter().map(|s| s.percent).collect();
    assert_eq!(percents, vec![100, 50, 50, 100]);
    assert_eq!(branch.average_percent, 75);
    assert_eq!(map.average_percent, 75);
    // Tie between b and c: the lowest position wins.
    assert_eq!(branch.weakest_skill_key.as_ref().unwrap().as_str(), "b");
    let below: Vec<bool> = branch.skills.iter().map(|s| s.below_target).collect();
    assert_eq!(below, vec![false, true, true, false]);
    assert_eq!(map.final_assessment, FinalAssessmentStatus::Locked);
}

#[tokio::test]
async fn percent_follows_the_target_level_and_rounds_half_up() {
    let f = fixture().await;
    f.store(&flat_tree(), SkillsState::Confirmed).await;
    f.set_level("a", 3).await;
    f.topics
        .update(
            USER,
            f.topic,
            UpdateTopic {
                target_level: Some(RawLevel::Value(5)),
                ..UpdateTopic::default()
            },
        )
        .await
        .unwrap();
    let map = f.skills.map(USER, f.topic).await.unwrap();
    assert_eq!(map.target_level, TargetLevel::Five);
    assert_eq!(map.branches[0].skills[0].percent, 60);
    // 60 + 0 + 0 + 0 over four skills is 15.
    assert_eq!(map.branches[0].average_percent, 15);
}

#[tokio::test]
async fn retired_skills_are_listed_but_left_out_of_the_aggregates() {
    let f = fixture().await;
    f.store(&flat_tree(), SkillsState::Confirmed).await;
    f.set_level("a", 4).await;
    let mut branches = f.repo.branches(USER, f.topic).await.unwrap();
    let mut retired = branches[0].skills[3].clone();
    retired.status = SkillStatus::Retired;
    f.repo.update_skill(USER, f.topic, &retired).await.unwrap();
    branches.clear();
    let map = f.skills.map(USER, f.topic).await.unwrap();
    let branch = &map.branches[0];
    assert_eq!(branch.skills.len(), 4);
    assert!(!branch.skills[3].below_target);
    // a: 100, b and c: 0, d retired: (100 + 0 + 0) / 3 = 33.
    assert_eq!(branch.average_percent, 33);
    assert_eq!(map.average_percent, 33);
    assert_eq!(branch.weakest_skill_key.as_ref().unwrap().as_str(), "b");
}

#[tokio::test]
async fn a_tree_has_branches_in_order_and_unlocks_the_final_assessment_at_target() {
    let f = fixture().await;
    let tree = SkillTree::tree(vec![
        BranchDraft {
            key: "basics".into(),
            name: "Basics".into(),
            skills: ["a", "b", "c"].map(draft).to_vec(),
        },
        BranchDraft {
            key: "advanced".into(),
            name: "Advanced".into(),
            skills: ["d", "e", "f"].map(draft).to_vec(),
        },
    ])
    .unwrap();
    f.store(&tree, SkillsState::Confirmed).await;
    let map = f.skills.map(USER, f.topic).await.unwrap();
    assert_eq!(map.structure, SkillStructure::Tree);
    let keys: Vec<&str> = map.branches.iter().map(|b| b.key.as_str()).collect();
    assert_eq!(keys, vec!["basics", "advanced"]);
    assert_eq!(map.final_assessment, FinalAssessmentStatus::Locked);
    for key in ["a", "b", "c", "d", "e", "f"] {
        f.set_level(key, 4).await;
    }
    // Socratic: skills at target are not enough, every branch must be passed.
    let map = f.skills.map(USER, f.topic).await.unwrap();
    assert_eq!(map.final_assessment, FinalAssessmentStatus::Locked);
    assert!(map.branches.iter().all(|b| b.average_percent == 100));
    #[allow(clippy::items_after_statements)] // next to its only uses
    async fn pass(f: &Fixture, key: &str) {
        f.repo
            .set_branch_status(
                USER,
                f.topic,
                &SkillKey::parse(key).unwrap(),
                BranchStatus::Passed,
            )
            .await
            .unwrap();
    }
    pass(&f, "basics").await;
    let map = f.skills.map(USER, f.topic).await.unwrap();
    assert_eq!(map.branches[0].status, BranchStatus::Passed);
    assert_eq!(map.final_assessment, FinalAssessmentStatus::Locked);
    pass(&f, "advanced").await;
    let map = f.skills.map(USER, f.topic).await.unwrap();
    assert_eq!(map.final_assessment, FinalAssessmentStatus::Available);
    assert_eq!(map.final_assessment_available_at, None);
}

#[tokio::test]
async fn another_users_topic_is_not_found() {
    let f = fixture().await;
    let stranger = UserId::new(uuid::Uuid::from_u128(77));
    assert!(matches!(
        f.skills.map(stranger, f.topic).await,
        Err(AppError::NotFound)
    ));
    assert!(matches!(
        f.skills.confirm(stranger, f.topic, Some(1)).await,
        Err(AppError::NotFound)
    ));
}

#[tokio::test]
async fn confirming_moves_the_state_and_announces_the_topic() {
    let f = fixture().await;
    f.store(&flat_tree(), SkillsState::Proposed).await;
    let map = f.skills.confirm(USER, f.topic, Some(1)).await.unwrap();
    assert_eq!(map.status, MapStatus::Confirmed);
    assert_eq!(f.topic().await.skills_state, SkillsState::Confirmed);
    let events = f.events.snapshot();
    assert!(matches!(
        &events.last().unwrap().payload,
        TopicEventPayload::TopicUpdated(t) if t.skills_state == SkillsState::Confirmed
    ));
}

#[tokio::test]
async fn confirming_works_in_standard_mode_too() {
    let f = fixture().await;
    f.store(&flat_tree(), SkillsState::Proposed).await;
    f.topics
        .update(
            USER,
            f.topic,
            UpdateTopic {
                tutoring_mode: Some("standard".into()),
                ..UpdateTopic::default()
            },
        )
        .await
        .unwrap();
    f.skills.confirm(USER, f.topic, Some(1)).await.unwrap();
    assert_eq!(f.topic().await.skills_state, SkillsState::Confirmed);
}

#[tokio::test]
async fn confirm_aimed_at_an_older_version_is_a_conflict() {
    let f = fixture().await;
    f.store(&flat_tree(), SkillsState::Proposed).await;
    // Version 2 is the open one now (a mission change regenerated the map).
    f.set_state(SkillsState::Generating).await;
    let at = datetime!(2026-11-09 10:00:00 UTC);
    f.repo
        .transition_skills_state(
            USER,
            f.topic,
            SkillsState::Generating,
            SkillsState::Proposed,
            SkillsStamps {
                version: Some(2),
                proposed_at: Some(at),
                confirmed_at: None,
            },
            at,
        )
        .await
        .unwrap();
    let r = f.skills.confirm(USER, f.topic, Some(1)).await;
    assert!(
        matches!(r, Err(AppError::Conflict(ConflictReason::SkillsNotOpen))),
        "{r:?}"
    );
    assert_eq!(f.topic().await.skills_state, SkillsState::Proposed);
    f.skills.confirm(USER, f.topic, Some(2)).await.unwrap();
}

#[tokio::test]
async fn confirm_refuses_what_is_not_open() {
    let f = fixture().await;
    let conflict = |r: Result<_, AppError>| {
        assert!(
            matches!(r, Err(AppError::Conflict(ConflictReason::SkillsNotOpen))),
            "{r:?}"
        );
    };
    // Nothing proposed yet, and the decomposition being generated.
    conflict(f.skills.confirm(USER, f.topic, Some(1)).await);
    f.set_state(SkillsState::Generating).await;
    conflict(f.skills.confirm(USER, f.topic, Some(1)).await);
    // A version other than the open one, then a second confirmation.
    f.store(&flat_tree(), SkillsState::Proposed).await;
    conflict(f.skills.confirm(USER, f.topic, Some(2)).await);
    f.skills.confirm(USER, f.topic, Some(1)).await.unwrap();
    conflict(f.skills.confirm(USER, f.topic, Some(1)).await);
}

#[tokio::test]
async fn confirm_needs_a_version() {
    let f = fixture().await;
    f.store(&flat_tree(), SkillsState::Proposed).await;
    let err = f.skills.confirm(USER, f.topic, None).await.unwrap_err();
    let AppError::Validation(v) = err else {
        panic!("expected a validation error");
    };
    assert_eq!(
        (v[0].field, v[0].issue),
        ("version", domain::IssueKind::Invalid)
    );
    assert_eq!(f.topic().await.skills_state, SkillsState::Proposed);
}

#[tokio::test]
async fn changing_mode_and_target_keeps_levels_evidence_and_completion() {
    let f = fixture().await;
    f.store(&flat_tree(), SkillsState::Confirmed).await;
    f.set_level("a", 3).await;
    let before = f.repo.branches(USER, f.topic).await.unwrap();
    let patch = |mode: &str, target: i64| UpdateTopic {
        tutoring_mode: Some(mode.into()),
        target_level: Some(RawLevel::Value(target)),
        ..UpdateTopic::default()
    };
    let standard = f
        .topics
        .update(USER, f.topic, patch("standard", 5))
        .await
        .unwrap();
    assert_eq!(standard.tutoring_mode, TopicMode::Standard);
    assert_eq!(standard.target_level, TargetLevel::Five);
    let back = f
        .topics
        .update(USER, f.topic, patch("socratic", 4))
        .await
        .unwrap();
    assert_eq!(back.tutoring_mode, TopicMode::Socratic);
    // No level, branch status or completion was touched by either change.
    assert_eq!(f.repo.branches(USER, f.topic).await.unwrap(), before);
    assert_eq!(back.completion, TopicCompletion::InProgress);
    assert_eq!(back.skills_state, SkillsState::Confirmed);
    assert_eq!(back.state, standard.state);
}

impl Fixture {
    /// A confirmed flat topic marked completed, with the given levels.
    async fn completed_with(&self, levels: [u8; 4]) {
        self.store(&flat_tree(), SkillsState::Confirmed).await;
        for (key, n) in ["a", "b", "c", "d"].into_iter().zip(levels) {
            self.set_level(key, n).await;
        }
        let at = datetime!(2026-11-08 10:00:00 UTC);
        self.repo
            .update_completion(USER, self.topic, TopicCompletion::Completed, Some(at))
            .await
            .unwrap();
    }

    async fn retarget(&self, target: i64) -> Topic {
        let patch = UpdateTopic {
            target_level: Some(RawLevel::Value(target)),
            ..UpdateTopic::default()
        };
        self.topics.update(USER, self.topic, patch).await.unwrap()
    }
}

#[tokio::test]
async fn raising_the_target_of_a_completed_topic_with_two_below_needs_recheck() {
    let f = fixture().await;
    f.completed_with([5, 4, 4, 5]).await;
    let before = f.events.snapshot().len();
    let updated = f.retarget(5).await;
    assert_eq!(updated.completion, TopicCompletion::NeedsRecheck);
    assert_eq!(updated.completed_at, None);
    let stored = f.topic().await;
    assert_eq!(stored.completion, TopicCompletion::NeedsRecheck);
    assert_eq!(stored.target_level, TargetLevel::Five);
    let events = f.events.snapshot();
    assert_eq!(events.len(), before + 1);
    let TopicEventPayload::TopicUpdated(t) = &events.last().unwrap().payload else {
        panic!("expected topic_updated");
    };
    assert_eq!(t.completion, TopicCompletion::NeedsRecheck);
}

#[tokio::test]
async fn raising_the_target_with_one_skill_below_keeps_the_topic_completed() {
    let f = fixture().await;
    f.completed_with([5, 4, 5, 5]).await;
    let updated = f.retarget(5).await;
    assert_eq!(updated.completion, TopicCompletion::Completed);
    assert_eq!(f.topic().await.completion, TopicCompletion::Completed);
    assert!(f.topic().await.completed_at.is_some());
}

#[tokio::test]
async fn raising_the_target_of_an_in_progress_topic_changes_no_completion() {
    let f = fixture().await;
    f.store(&flat_tree(), SkillsState::Confirmed).await;
    for key in ["a", "b", "c", "d"] {
        f.set_level(key, 4).await;
    }
    let updated = f.retarget(5).await;
    assert_eq!(updated.completion, TopicCompletion::InProgress);
    assert_eq!(f.topic().await.completion, TopicCompletion::InProgress);
}

#[tokio::test]
async fn a_retried_patch_with_the_same_target_ends_needs_recheck() {
    let f = fixture().await;
    // Completed although two skills are below the (unchanged) target: the state
    // a first PATCH that failed halfway would leave behind.
    f.completed_with([4, 4, 3, 3]).await;
    let updated = f.retarget(4).await;
    assert_eq!(updated.completion, TopicCompletion::NeedsRecheck);
    assert_eq!(f.topic().await.completion, TopicCompletion::NeedsRecheck);
    // Retrying again changes nothing.
    assert_eq!(
        f.retarget(4).await.completion,
        TopicCompletion::NeedsRecheck
    );
}

#[tokio::test]
async fn a_mode_only_patch_leaves_completion_alone() {
    let f = fixture().await;
    f.completed_with([4, 4, 3, 3]).await;
    let patch = UpdateTopic {
        tutoring_mode: Some("standard".into()),
        ..UpdateTopic::default()
    };
    let updated = f.topics.update(USER, f.topic, patch).await.unwrap();
    assert_eq!(updated.completion, TopicCompletion::Completed);
    assert_eq!(f.topic().await.completion, TopicCompletion::Completed);
}

#[tokio::test]
async fn a_map_without_active_skills_averages_zero() {
    let f = fixture().await;
    f.store(&flat_tree(), SkillsState::Confirmed).await;
    for skill in f.repo.branches(USER, f.topic).await.unwrap()[0]
        .skills
        .clone()
    {
        let mut retired = skill;
        retired.status = SkillStatus::Retired;
        f.repo.update_skill(USER, f.topic, &retired).await.unwrap();
    }
    let map = f.skills.map(USER, f.topic).await.unwrap();
    assert_eq!(map.average_percent, 0);
}

#[tokio::test]
async fn lowering_the_target_never_completes_the_topic() {
    let f = fixture().await;
    f.store(&flat_tree(), SkillsState::Confirmed).await;
    f.retarget(5).await;
    for key in ["a", "b", "c", "d"] {
        f.set_level(key, 4).await;
    }
    let lowered = f.retarget(4).await;
    assert_eq!(lowered.completion, TopicCompletion::InProgress);
    assert_eq!(f.topic().await.completion, TopicCompletion::InProgress);
}

#[tokio::test]
async fn tutoring_changes_validate_and_a_same_value_is_a_noop() {
    let f = fixture().await;
    let issues = |e: AppError| match e {
        AppError::Validation(v) => v
            .into_iter()
            .map(|i| (i.field, i.issue))
            .collect::<Vec<_>>(),
        other => panic!("expected validation, got {other:?}"),
    };
    let err = f
        .topics
        .update(
            USER,
            f.topic,
            UpdateTopic {
                tutoring_mode: Some("zen".into()),
                target_level: Some(RawLevel::Value(3)),
                ..UpdateTopic::default()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(
        issues(err),
        vec![
            ("tutoring_mode", domain::IssueKind::Invalid),
            ("target_level", domain::IssueKind::Invalid)
        ]
    );
    for bad in [
        RawLevel::Invalid,
        RawLevel::Value(0),
        RawLevel::Value(6),
        RawLevel::Value(-4),
        RawLevel::Value(260),
        RawLevel::Value(i64::MAX),
    ] {
        let err = f
            .topics
            .update(
                USER,
                f.topic,
                UpdateTopic {
                    target_level: Some(bad),
                    ..UpdateTopic::default()
                },
            )
            .await
            .unwrap_err();
        assert_eq!(
            issues(err),
            vec![("target_level", domain::IssueKind::Invalid)]
        );
    }
    let same = f
        .topics
        .update(
            USER,
            f.topic,
            UpdateTopic {
                tutoring_mode: Some("socratic".into()),
                target_level: Some(RawLevel::Value(4)),
                ..UpdateTopic::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(same.updated_at, f.topic().await.created_at);
    assert!(
        f.events
            .snapshot()
            .iter()
            .all(|e| !matches!(e.payload, TopicEventPayload::TopicUpdated(_)))
    );
}

#[tokio::test]
async fn the_map_returns_the_stored_version_and_timestamps_and_confirm_sets_the_time() {
    let f = fixture().await;
    f.store(&flat_tree(), SkillsState::Proposed).await;
    let proposed = f.skills.map(USER, f.topic).await.unwrap();
    let at = datetime!(2026-11-08 10:00:00 UTC);
    assert_eq!(
        (
            proposed.version,
            proposed.proposed_at,
            proposed.confirmed_at
        ),
        (Some(1), Some(at), None)
    );
    f.skills.confirm(USER, f.topic, Some(1)).await.unwrap();
    let confirmed = f.skills.map(USER, f.topic).await.unwrap();
    assert_eq!(
        (
            confirmed.version,
            confirmed.proposed_at,
            confirmed.confirmed_at
        ),
        (Some(1), Some(at), Some(at))
    );
    let generating = fixture().await;
    let map = generating.skills.map(USER, generating.topic).await.unwrap();
    assert_eq!(
        (map.version, map.proposed_at, map.confirmed_at),
        (None, None, None)
    );
}

async fn store_branches(f: &Fixture, branches: &[domain::SkillBranch], state: SkillsState) {
    f.repo.replace_tree(USER, f.topic, branches).await.unwrap();
    f.set_state(state).await;
}

#[tokio::test]
async fn a_branch_whose_skills_all_moved_away_is_not_returned() {
    let f = fixture().await;
    let two = |a: [&str; 3], b: [&str; 3]| {
        SkillTree::tree(vec![
            BranchDraft {
                key: "basics".into(),
                name: "Basics".into(),
                skills: a.map(draft).to_vec(),
            },
            BranchDraft {
                key: "advanced".into(),
                name: "Advanced".into(),
                skills: b.map(draft).to_vec(),
            },
        ])
        .unwrap()
    };
    let first = two(["a", "b", "g"], ["c", "d", "h"]);
    // "c" moves to basics; "d" and "h" are dropped: advanced keeps retired skills only.
    let second = SkillTree::tree(vec![
        BranchDraft {
            key: "basics".into(),
            name: "Basics".into(),
            skills: ["a", "b", "g", "c"].map(draft).to_vec(),
        },
        BranchDraft {
            key: "other".into(),
            name: "Other".into(),
            skills: ["e", "f", "i"].map(draft).to_vec(),
        },
    ])
    .unwrap();
    let merged = crate::skill_version::merge(first.branches(), &second);
    assert!(merged.iter().any(|b| b.key.as_str() == "advanced"));
    store_branches(&f, &merged, SkillsState::Confirmed).await;
    let map = f.skills.map(USER, f.topic).await.unwrap();
    let keys: Vec<&str> = map.branches.iter().map(|b| b.key.as_str()).collect();
    assert_eq!(keys, vec!["basics", "other"]);
    // The skills stay stored.
    let stored = f.repo.branches(USER, f.topic).await.unwrap();
    assert!(stored.iter().any(|b| b.key.as_str() == "advanced"));
}

#[tokio::test]
async fn a_returned_branch_lists_retired_skills_after_the_active_ones() {
    let f = fixture().await;
    f.store(&flat_tree(), SkillsState::Confirmed).await;
    let mut branches = f.repo.branches(USER, f.topic).await.unwrap();
    // The first skill is retired in place, so it is stored before the rest.
    let mut retired = branches[0].skills[0].clone();
    retired.status = SkillStatus::Retired;
    f.repo.update_skill(USER, f.topic, &retired).await.unwrap();
    branches.clear();
    let map = f.skills.map(USER, f.topic).await.unwrap();
    let order: Vec<(&str, SkillStatus)> = map.branches[0]
        .skills
        .iter()
        .map(|s| (s.skill.key.as_str(), s.skill.status))
        .collect();
    assert_eq!(
        order,
        vec![
            ("b", SkillStatus::Active),
            ("c", SkillStatus::Active),
            ("d", SkillStatus::Active),
            ("a", SkillStatus::Retired),
        ]
    );
}

#[tokio::test]
async fn while_generating_after_a_change_version_and_stamps_are_null_but_branches_stay() {
    let f = fixture().await;
    f.store(&flat_tree(), SkillsState::Confirmed).await;
    let at = datetime!(2026-11-08 10:00:00 UTC);
    let from = f.topic().await.skills_state;
    let stamps = SkillsStamps {
        version: Some(1),
        proposed_at: Some(at),
        confirmed_at: Some(at),
    };
    assert!(
        f.repo
            .transition_skills_state(USER, f.topic, from, SkillsState::Generating, stamps, at)
            .await
            .unwrap()
    );
    let map = f.skills.map(USER, f.topic).await.unwrap();
    assert_eq!(map.status, MapStatus::Generating);
    assert_eq!(
        (map.version, map.proposed_at, map.confirmed_at),
        (None, None, None)
    );
    assert_eq!(map.branches.len(), 1);
    let r = f.skills.confirm(USER, f.topic, Some(1)).await;
    assert!(matches!(
        r,
        Err(AppError::Conflict(ConflictReason::SkillsNotOpen))
    ));
}

#[tokio::test]
async fn standard_mode_unlocks_the_final_assessment_with_the_skills_alone() {
    let f = fixture().await;
    f.store(&flat_tree(), SkillsState::Confirmed).await;
    f.topics
        .update(
            USER,
            f.topic,
            UpdateTopic {
                tutoring_mode: Some("standard".into()),
                ..UpdateTopic::default()
            },
        )
        .await
        .unwrap();
    let map = f.skills.map(USER, f.topic).await.unwrap();
    assert_eq!(map.final_assessment, FinalAssessmentStatus::Locked);
    for key in ["a", "b", "c", "d"] {
        f.set_level(key, 4).await;
    }
    // The branch is not passed and nothing else is needed.
    let map = f.skills.map(USER, f.topic).await.unwrap();
    assert_ne!(map.branches[0].status, BranchStatus::Passed);
    assert_eq!(map.final_assessment, FinalAssessmentStatus::Available);
}

#[tokio::test]
async fn the_final_assessment_is_locked_until_the_map_is_confirmed_in_socratic_mode() {
    let f = fixture().await;
    f.store(&flat_tree(), SkillsState::Proposed).await;
    for key in ["a", "b", "c", "d"] {
        f.set_level(key, 4).await;
    }
    f.repo
        .set_branch_status(
            USER,
            f.topic,
            &SkillKey::parse("main").unwrap(),
            BranchStatus::Passed,
        )
        .await
        .unwrap();
    let map = f.skills.map(USER, f.topic).await.unwrap();
    assert_eq!(map.final_assessment, FinalAssessmentStatus::Locked);
    f.set_state(SkillsState::Confirmed).await;
    let map = f.skills.map(USER, f.topic).await.unwrap();
    assert_eq!(map.final_assessment, FinalAssessmentStatus::Available);
}

#[tokio::test]
async fn a_completed_socratic_topic_does_not_offer_the_final_assessment() {
    let f = fixture().await;
    f.completed_with([4, 4, 4, 4]).await;
    f.repo
        .set_branch_status(
            USER,
            f.topic,
            &SkillKey::parse("main").unwrap(),
            BranchStatus::Passed,
        )
        .await
        .unwrap();
    let map = f.skills.map(USER, f.topic).await.unwrap();
    assert_eq!(map.completion, TopicCompletion::Completed);
    assert_eq!(map.final_assessment, FinalAssessmentStatus::Locked);
    // Standard mode has no path, so the skills alone decide.
    f.topics
        .update(
            USER,
            f.topic,
            UpdateTopic {
                tutoring_mode: Some("standard".into()),
                ..UpdateTopic::default()
            },
        )
        .await
        .unwrap();
    let map = f.skills.map(USER, f.topic).await.unwrap();
    assert_eq!(map.final_assessment, FinalAssessmentStatus::Available);
}

// ----------------------------------------------------- stored assessments

impl Fixture {
    /// A finished final assessment with a stored result.
    async fn final_assessment(
        &self,
        status: domain::AssessmentStatus,
        ended: time::OffsetDateTime,
    ) {
        let job = domain::JobId::new(uuid::Uuid::from_u128(
            900 + u128::from(ended.unix_timestamp().unsigned_abs()),
        ));
        let new = domain::GeneratedLesson {
            quality_warnings: vec![],
            id: domain::LessonId::new(uuid::Uuid::from_u128(job.as_uuid().as_u128() + 1)),
            topic_id: self.topic,
            job_id: job,
            meta: domain::LessonMeta {
                title: "L".into(),
                objective: "o".into(),
                estimated_minutes: 5,
                catalog_version: 1,
            },
            mission_version: 1,
            tutoring_mode: TopicMode::Socratic,
            kind: domain::LessonKind::FinalAssessment,
            branch_key: None,
            skill_keys: vec![],
            document: serde_json::json!({}),
            plan: serde_json::json!({}),
            component_requests: vec![],
            created_at: ended,
        };
        let lesson = domain::LessonRepository::insert_generated(&*self.repo, &new)
            .await
            .unwrap();
        let result = domain::AssessmentResult {
            status,
            failed_skill_keys: vec![],
            integrated_passed: None,
        };
        assert!(
            domain::LessonRepository::set_assessment_result(&*self.repo, lesson.id, &result, ended)
                .await
                .unwrap()
        );
    }

    /// A socratic topic whose branch is passed and every skill at target.
    async fn ready_for_the_final(&self) {
        self.store(&flat_tree(), SkillsState::Confirmed).await;
        self.repo
            .set_branch_status(
                USER,
                self.topic,
                &SkillKey::parse("main").unwrap(),
                BranchStatus::Passed,
            )
            .await
            .unwrap();
        for k in ["a", "b", "c", "d"] {
            self.set_level(k, 4).await;
        }
        self.topics
            .update(
                USER,
                self.topic,
                UpdateTopic {
                    tutoring_mode: Some("socratic".to_owned()),
                    ..UpdateTopic::default()
                },
            )
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_failed_final_assessment_cools_down_for_24_hours_then_is_available() {
    let f = fixture().await;
    f.ready_for_the_final().await;
    let ended = datetime!(2026-11-08 12:00:00 UTC);
    f.final_assessment(domain::AssessmentStatus::Failed, ended)
        .await;

    f.clock
        .set(ended + time::Duration::hours(23) + time::Duration::minutes(59));
    let map = f.skills.map(USER, f.topic).await.unwrap();
    assert_eq!(map.final_assessment, FinalAssessmentStatus::Cooldown);
    assert_eq!(
        map.final_assessment_available_at,
        Some(ended + time::Duration::hours(24))
    );
    // At exactly 24 hours the assessment is available again.
    f.clock.set(ended + time::Duration::hours(24));
    let map = f.skills.map(USER, f.topic).await.unwrap();
    assert_eq!(map.final_assessment, FinalAssessmentStatus::Available);
    assert_eq!(map.final_assessment_available_at, None);
}

#[tokio::test]
async fn a_passed_final_assessment_stays_passed_even_if_a_skill_is_demoted() {
    let f = fixture().await;
    f.ready_for_the_final().await;
    let ended = datetime!(2026-11-08 12:00:00 UTC);
    f.final_assessment(domain::AssessmentStatus::Passed, ended)
        .await;
    assert_eq!(
        f.skills.map(USER, f.topic).await.unwrap().final_assessment,
        FinalAssessmentStatus::Passed
    );
    f.set_level("a", 2).await;
    let map = f.skills.map(USER, f.topic).await.unwrap();
    assert_eq!(map.final_assessment, FinalAssessmentStatus::Passed);
    // The branch keeps its status through the demotion too (§4).
    assert_eq!(map.branches[0].status, BranchStatus::Passed);
}
