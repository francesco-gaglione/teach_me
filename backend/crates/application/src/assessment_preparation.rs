//! The `assessment_preparation` job (`docs/contracts/jobs.md` §1-2,
//! `chat.md` §6.1-6.2): writes the integrated problem of a final assessment
//! held in a chat session, and the points its answer is graded against. The
//! model call is [`AssessmentPreparer`]; [`RunAssessmentPreparation`] is the
//! job around it. The job's own `result` stays empty: the problem is stored on the
//! session until its `integrated` slot's turn.

use std::fmt::Write as _;
use std::sync::Arc;

use async_trait::async_trait;
use domain::llm::{LlmMessage, LlmProvider, LlmRequest, LlmRole, MessageRole, SystemBlock};
use domain::{
    ContentLanguage, GlossaryTerm, IntegratedProblem, JobErrorCode, JobProgress, JobResult,
    LearningRepository, Lesson, LessonRepository, MissionContent, MissionRepository,
    RUBRIC_POINT_MAX_CHARS, RUBRIC_POINTS_MAX, RUBRIC_POINTS_MIN, SkillBranch, SkillRepository,
    SkillStatus, Topic, TopicRepository, TopicTitle,
};
use serde_json::Value;

use crate::context::one_line;
use crate::jobs::{JobContext, JobFailure, JobHandler};
use crate::lesson_context::cut;
use crate::prompts::{RolePrompts, TemplateError, render_template_in};
use crate::structured::{
    self, OutputSchema, RepairSpec, Spent, bullet_problems, check_schema, final_text, parse_object,
};
use crate::tutor_sessions::TutorSessionService;

const KICKOFF: &str = "Procedi.";
const NONE: &str = "None.";
/// Glossary terms and lessons shown: the prompt only needs to avoid repeating
/// them, and a topic with more is rare.
const MAX_TERMS_SHOWN: u32 = 60;
const MAX_LESSONS_SHOWN: usize = 20;

/// What the problem is written from.
#[derive(Debug, Clone, Copy)]
pub struct PreparationInput<'a> {
    pub topic_title: &'a TopicTitle,
    pub language: ContentLanguage,
    pub mission: &'a MissionContent,
    /// Branches holding only their `active` skills.
    pub branches: &'a [SkillBranch],
    pub glossary: &'a [GlossaryTerm],
    pub lessons: &'a [Lesson],
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PreparationError {
    #[error("the prompt or its schema cannot be used: {0}")]
    Prompt(String),
    #[error("the model call failed: {0:?}")]
    Upstream(JobErrorCode),
    /// Still invalid after the one repair; the violations are the last ones.
    #[error("the problem is invalid after one repair ({} violations)", .0.len())]
    InvalidOutput(Vec<String>),
}

impl PreparationError {
    /// The code a job would fail with.
    #[must_use]
    pub const fn job_code(&self) -> JobErrorCode {
        match self {
            Self::Prompt(_) => JobErrorCode::Internal,
            Self::Upstream(code) => *code,
            Self::InvalidOutput(_) => JobErrorCode::InvalidOutput,
        }
    }
}

impl From<TemplateError> for PreparationError {
    fn from(e: TemplateError) -> Self {
        Self::Prompt(e.to_string())
    }
}

pub struct AssessmentPreparer {
    llm: Arc<dyn LlmProvider>,
    prompts: RolePrompts,
}

impl AssessmentPreparer {
    #[must_use]
    pub fn new(llm: Arc<dyn LlmProvider>, prompts: RolePrompts) -> Self {
        Self { llm, prompts }
    }

    /// One call plus, if the output breaks a rule, one repair. `spent` sums the
    /// calls made, also when this fails. The mid-tier `Generator` role writes
    /// it: the work is writing a problem, not planning or grading.
    pub async fn prepare(
        &self,
        input: &PreparationInput<'_>,
        spent: &mut Spent,
    ) -> Result<IntegratedProblem, PreparationError> {
        let role = &self.prompts;
        let schema = role
            .output_schema
            .ok_or_else(|| PreparationError::Prompt("no output schema".into()))
            .and_then(|raw| {
                OutputSchema::parse(raw, "assessment_preparation")
                    .map_err(|e| PreparationError::Prompt(e.to_string()))
            })?;
        let context = render_template_in(
            role.context_template,
            input.language,
            &[
                ("topic_title", &one_line(input.topic_title.as_str())),
                ("mission_why", &one_line(input.mission.why())),
                ("skills_section", &skills_section(input.branches)),
                ("glossary_section", &glossary_section(input.glossary)),
                ("lessons_section", &lessons_section(input.lessons)),
            ],
        )?;
        let system = vec![
            SystemBlock {
                text: role.system.to_owned(),
                cache_breakpoint: true,
            },
            SystemBlock {
                text: context,
                cache_breakpoint: false,
            },
        ];
        let mut request = LlmRequest::new(LlmRole::Generator, "assessment_preparation.write");
        request.system.clone_from(&system);
        request.messages = vec![LlmMessage::text(MessageRole::User, KICKOFF)];
        request.output = schema.format();
        let response = structured::call_complete(self.llm.as_ref(), role.version, &request, spent)
            .await
            .map_err(PreparationError::Upstream)?;
        let text = final_text(&response.message);
        let problems = match check(&text, &schema) {
            Ok(problem) => return Ok(problem),
            Err(problems) => problems,
        };
        tracing::warn!(
            problems = problems.len(),
            "assessment problem rejected, repairing"
        );
        let message = render_template_in(
            role.repair_template,
            input.language,
            &[
                ("errors", &bullet_problems(&problems)),
                ("previous_output", &text),
            ],
        )?;
        let spec = RepairSpec {
            role: LlmRole::Generator,
            trace_label: "assessment_preparation.repair",
            system,
            schema: &schema,
            prompt_version: role.version,
            max_output_tokens: None,
            strict: true,
        };
        let fixed = structured::repair_once(self.llm.as_ref(), &spec, message, spent)
            .await
            .map_err(PreparationError::Upstream)?;
        check(&fixed, &schema).map_err(PreparationError::InvalidOutput)
    }
}

/// The checks the schema cannot state (`prompts/README.md`: the strict subset
/// has no `minItems` / `maxLength`). Messages are in Italian, like the other
/// repair requests.
fn check(text: &str, schema: &OutputSchema) -> Result<IntegratedProblem, Vec<String>> {
    let value = parse_object(text)?;
    let mut problems = check_schema(&value, &schema.schema);
    if !problems.is_empty() {
        return Err(problems);
    }
    let prepared = value["prepared_text"].as_str().unwrap_or_default().trim();
    if prepared.is_empty() {
        problems.push("prepared_text: il testo del problema è vuoto.".to_owned());
    }
    let points: Vec<String> = value["rubric_points"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|p| p.trim().to_owned())
        .collect();
    if !(RUBRIC_POINTS_MIN..=RUBRIC_POINTS_MAX).contains(&points.len()) {
        problems.push(format!(
            "rubric_points: ci sono {} punti, devono essere da {RUBRIC_POINTS_MIN} a {RUBRIC_POINTS_MAX}.",
            points.len()
        ));
    }
    for (i, point) in points.iter().enumerate() {
        let n = point.chars().count();
        if !(1..=RUBRIC_POINT_MAX_CHARS).contains(&n) {
            problems.push(format!(
                "rubric_points[{i}]: {n} caratteri, devono essere da 1 a {RUBRIC_POINT_MAX_CHARS}."
            ));
        }
    }
    if problems.is_empty() {
        Ok(IntegratedProblem {
            text: prepared.to_owned(),
            points,
        })
    } else {
        Err(problems)
    }
}

/// `- [key] (branch) description`, one line per active skill.
fn skills_section(branches: &[SkillBranch]) -> String {
    let mut out = String::new();
    for branch in branches {
        for skill in branch
            .skills
            .iter()
            .filter(|s| s.status == SkillStatus::Active)
        {
            let _ = writeln!(
                out,
                "- [{}] ({}) {}",
                skill.key,
                one_line(&branch.name),
                one_line(&skill.description)
            );
        }
    }
    let out = out.trim_end();
    if out.is_empty() {
        NONE.to_owned()
    } else {
        out.to_owned()
    }
}

fn glossary_section(terms: &[GlossaryTerm]) -> String {
    if terms.is_empty() {
        return NONE.to_owned();
    }
    terms
        .iter()
        .map(|t| {
            format!(
                "- {}: {}",
                one_line(&t.term),
                cut(&one_line(&t.definition), 160)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The newest lessons by title and objective: what the person has already
/// seen, so the problem does not reuse it.
fn lessons_section(lessons: &[Lesson]) -> String {
    let mut sorted: Vec<&Lesson> = lessons.iter().collect();
    sorted.sort_by_key(|l| l.number);
    let from = sorted.len().saturating_sub(MAX_LESSONS_SHOWN);
    let lines: Vec<String> = sorted[from..]
        .iter()
        .map(|l| {
            format!(
                "- \"{}\": {}",
                one_line(&l.title),
                cut(&one_line(&l.objective), 200)
            )
        })
        .collect();
    if lines.is_empty() {
        NONE.to_owned()
    } else {
        lines.join("\n")
    }
}

/// Handler of `assessment_preparation` jobs.
pub struct RunAssessmentPreparation {
    topics: Arc<dyn TopicRepository>,
    missions: Arc<dyn MissionRepository>,
    skills: Arc<dyn SkillRepository>,
    learning: Arc<dyn LearningRepository>,
    lessons: Arc<dyn LessonRepository>,
    sessions: Arc<TutorSessionService>,
    preparer: AssessmentPreparer,
}

impl RunAssessmentPreparation {
    #[must_use]
    pub fn new(
        topics: Arc<dyn TopicRepository>,
        missions: Arc<dyn MissionRepository>,
        skills: Arc<dyn SkillRepository>,
        learning: Arc<dyn LearningRepository>,
        lessons: Arc<dyn LessonRepository>,
        sessions: Arc<TutorSessionService>,
        preparer: AssessmentPreparer,
    ) -> Self {
        Self {
            topics,
            missions,
            skills,
            learning,
            lessons,
            sessions,
            preparer,
        }
    }
}

#[async_trait]
impl JobHandler for RunAssessmentPreparation {
    fn needs_llm(&self) -> bool {
        true
    }

    async fn run(&self, ctx: &JobContext) -> Result<JobResult, JobFailure> {
        self.prepare(ctx)
            .await
            .map(|()| JobResult::Empty)
            .map_err(JobFailure)
    }
}

/// An error nobody can act on: logged, and the job fails as `internal`.
fn internal(what: &str, e: &dyn std::fmt::Display) -> JobErrorCode {
    tracing::error!(error = %e, "assessment preparation: cannot {what}");
    JobErrorCode::Internal
}

impl RunAssessmentPreparation {
    /// Safe to run again (a restart, a retry): a session that is no longer
    /// waiting ends the run. Storing the problem and activating the session is
    /// one write, so a session is never left active without its problem. A
    /// session closed between the problem being written and stored ends the
    /// run quietly too (`finish_preparation`).
    async fn prepare(&self, ctx: &JobContext) -> Result<(), JobErrorCode> {
        let job = ctx.job().await;
        let Some(topic) = self
            .topics
            .get_system(job.topic_id)
            .await
            .map_err(|e| internal("read the topic", &e))?
        else {
            tracing::warn!(job = %job.id, "assessment preparation: the topic is gone");
            return Err(JobErrorCode::Internal);
        };
        let user = topic.user_id;
        if self
            .sessions
            .preparing_final(user, topic.id)
            .await
            .map_err(|e| internal("read the session", &e))?
            .is_none()
        {
            // Abandoned while the job waited: nobody needs the problem.
            tracing::info!(job = %job.id, "assessment preparation: no session is waiting");
            return Ok(());
        }
        let problem = self.write(ctx, &topic).await?;
        let lang = ctx.language();
        ctx.progress(
            JobProgress::step("saving")
                .with_message(lang.pick("Salvo il problema", "I am saving the problem")),
        )
        .await;
        self.sessions
            .finish_preparation(user, topic.id, &problem)
            .await
            .map_err(|e| internal("store the problem", &e))
    }

    async fn write(
        &self,
        ctx: &JobContext,
        topic: &Topic,
    ) -> Result<IntegratedProblem, JobErrorCode> {
        let job = ctx.job().await;
        let topic_id = topic.id;
        let Some(mission) = self
            .missions
            .current(topic_id)
            .await
            .map_err(|e| internal("read the mission", &e))?
        else {
            tracing::error!(job = %job.id, "assessment preparation: the topic has no confirmed mission");
            return Err(JobErrorCode::Internal);
        };
        let stored = self
            .skills
            .branches(topic.user_id, topic_id)
            .await
            .map_err(|e| internal("read the skills", &e))?;
        let branches: Vec<SkillBranch> = stored
            .into_iter()
            .map(|mut b| {
                b.skills.retain(|s| s.status == SkillStatus::Active);
                b
            })
            .filter(|b| !b.skills.is_empty())
            .collect();
        if branches.is_empty() {
            tracing::error!(job = %job.id, "assessment preparation: the topic has no active skills");
            return Err(JobErrorCode::Internal);
        }
        let glossary = self
            .learning
            .list_terms(topic_id, None, MAX_TERMS_SHOWN)
            .await
            .map_err(|e| internal("read the glossary", &e))?;
        let lessons = self
            .lessons
            .all_in_topic(topic_id)
            .await
            .map_err(|e| internal("read the lessons", &e))?;

        let lang = ctx.language();
        ctx.progress(JobProgress::step("writing").with_message(lang.pick(
            "Scrivo il problema finale",
            "I am writing the final problem",
        )))
        .await;
        let input = PreparationInput {
            topic_title: &topic.title,
            language: topic.language,
            mission: &mission.content,
            branches: &branches,
            glossary: &glossary,
            lessons: &lessons,
        };
        let mut spent = Spent::default();
        let outcome = self.preparer.prepare(&input, &mut spent).await;
        tracing::info!(
            job = %job.id,
            calls = spent.calls,
            input_tokens = spent.usage.input_tokens,
            output_tokens = spent.usage.output_tokens,
            "assessment preparation: model calls"
        );
        outcome.map_err(|e| {
            match &e {
                PreparationError::InvalidOutput(problems) => {
                    tracing::warn!(job = %job.id, problems = problems.len(), "assessment preparation: invalid output");
                }
                other => tracing::error!(job = %job.id, error = %other, "assessment preparation failed"),
            }
            e.job_code()
        })
    }
}
