# teach_me - Android app

Kotlin, Jetpack Compose on `androidx.compose.foundation` (custom design system, no Material), Hilt (KSP),
Ktor (OkHttp engine) + kotlinx.serialization, Navigation Compose (type-safe), DataStore.

## Build

The build needs **JDK 21** (the system JDK may be newer). Do not commit machine paths:

```
export JAVA_HOME=/path/to/jdk-21          # e.g. ~/.jdks/ms-21.0.12.1
echo "sdk.dir=/path/to/Android/Sdk" > local.properties   # git-ignored
./gradlew ktlintCheck lint testDebugUnitTest assembleDebug
```

Versions are pinned in `gradle/libs.versions.toml`; the Gradle wrapper pins Gradle.
`compileSdk` is 37 (current AndroidX/OkHttp require it), `targetSdk` 35, `minSdk` 29.

## Modules

| Module | Role |
|---|---|
| `app` | Application, MainActivity, navigation, expanded list-detail container (`LibraryScreen`); `reminders/`: hourly WorkManager check of due review cards, notification, scheduler (ADR 0012) |
| `core:designsystem` | `TeachTheme` + base components + Lucide icons + fonts |
| `core:model` | Pure Kotlin: session and user scope, LLM key state, health, API error, models and repository interfaces of folders/topics, mission, resources, chat, lessons, skills (`Skills.kt`), next step (`NextStep.kt`), Tutor sessions (`TutorSession.kt`), reviews, read aloud and dictation; the review reminder rules |
| `core:network` | Ktor client, one `*Api` per backend area (auth, folders/topics, mission, resources, documents, chat, lessons, skills, next step, Tutor sessions, reviews, audio, stt, calls), SSE, error parsing |
| `core:data` | Session (`SessionRepository`, token wrapped by the Android Keystore), per-user queues, LLM key monitor, `LibraryStateRepository`; the repository implementations of `core:model` (library, mission, resources, chat, lessons, `DefaultSkillsRepository`, `DefaultNextStepRepository`, `DefaultTutorSessionRepository`, reviews, audio, stt); `Media3ClipPlayer`; device `settings` DataStore; flash inbox; last notified review count per user |
| `core:ui` | Shared UI of the feature modules: dialog wiring, error mapping texts, topic state chip, dictation hosts, microphone and notification permission dialogs, LLM key notice and budget panel |
| `sdui` | Lesson renderer: block registry and native components (incl. `prediction` and the socratic loop of `open_answer`), exercise state and local grading |
| `feature:login` | Sign-in screen (address, user name, password) |
| `feature:settings` | Settings: account, sign out, LLM key (write only), change password, notifications, "Ascolto" (read aloud), "Dettatura" (dictation), connection test, licenses |
| `feature:home` | Folder list pane (stacked Home or left pane of the list-detail layout) |
| `feature:folder` | Folder (topics) pane and the Topic screen (tabs, topic settings with tutoring mode and target level, method introduction) |
| `feature:mission` | Topic tab "Mission": mission card, summary, preferences saved by the Tutor, research pointers; `TopicTab` and the tab row |
| `feature:resources` | Topic tab "Fonti": links, uploaded documents, research progress |
| `feature:chat` | Topic tab "Chat": messages, composer, Markdown, Tutor session strip and preparing panel |
| `feature:lesson` | Voice call session (`call/`: `CallSession`, `VoiceConversation` port, `CallLessonHost`, `CallVoiceFactory`; the call bar and start flow are described under "Voice call adapter"). `LessonCallController` (held by `LessonViewModel`: `startCall()`, `endCall()`, `callState`) is the `CallLessonHost` of the open lesson: `show_block`/`start_exercise` reveal the step of the block if needed and scroll to it (`CallScrollEffect`), and `CallSessionState.focusedBlockId` draws the ring of `lesson-call.md` §5 on the exercise (`Modifier.callFocus`; not the learner's highlights). `VoiceModule` binds `CallVoiceFactory`; without a binding `CallModule` gives an empty `Optional` and a call does not start, topic tabs "Lezioni" and "Cosa sai" (next step, skill map, progress), the lesson screen (steps, audio, highlights, ink, attempts), diagnostic and assessment lessons |
| `feature:review` | Review of due cards |

Convention plugins live in `build-logic/` (`teachme.android.application|library|compose|hilt|feature`,
`teachme.kotlin.library`).

## Review notifications (ADR 0012)

- **Check.** `ReviewAlerts.kt` in `core:model` holds the pure alert rule (`ReviewAlertRule`) and `ReviewReminderCheck`
  (`GET /reviews/due?limit=1`, rule, notifier, stored reference). `app/.../reminders/` has the `@HiltWorker`
  (`ReviewReminderWorker`, hourly, network constraint, `KEEP`), the notification (`AndroidReviewNotifier`, channel
  "Ripassi", fixed id) and `WorkManagerReviewReminderScheduler` (`schedule()`/`cancel()`; `cancel` also clears the
  notification). WorkManager starts on demand (Hilt factory in `TeachMeApplication`).
  The check waits for the stored session (`awaitReady`): a cold worker never reads `Loading` as "signed out". The worker
  first asks `ReviewReminderGate.mayRun()` (switch on and permission): otherwise it cancels itself, with no network.
  `ReviewNotifier.show` returns false when blocked, and then the stored reference is left alone; a silent update (no
  growth) only touches a notification still on screen (`setSilent`), so a dismissed one does not come back with sound.
- **Who decides.** `ReviewReminders.kt` in `core:model`: `ReviewReminderGate` is the only place that schedules or cancels.
  It runs when the session changes (`MainViewModel` collects `sessions.state`: signed in, then `sync()`; sign-out or a
  `401`, then `cancel()`), at every foreground return, from the Settings switch, and after the permission dialog.
  `sync()` schedules only with the switch on and the permission granted.
- **Switch.** "Notifiche dei ripassi" in Settings (`feature:settings`, `NotificationsCard`): on by default, stored only
  on the device (`ReviewReminderPrefs`, DataStore `review_reminders`, not per user). Turning it on without the permission
  asks for it; when the permission is missing the card says so and opens the system notification settings.
- **Permission.** `NotificationPermissionAsker` (`core:model`): asks from the switch, and once from the Home "Ripasso di
  oggi" card the first time it shows due cards (flag `permissionAsked`; any ask uses it up; never at start; not with the
  switch off). The dialog is `rememberNotificationPermissionRequest` in `core:ui` (no dialog before Android 13). "Granted" means the runtime
  permission, `areNotificationsEnabled()` and a "Ripassi" channel not at `IMPORTANCE_NONE`. The Home ask is marked as used
  only when the screen launches the dialog (`HomeViewModel.onNotificationPermissionRequested`).
- **Tap.** `ReviewIntents.openReview` (action `OPEN_REVIEW`, single top). `MainActivity` reads it at the first start and in
  `onNewIntent`, and keeps a pending request in `onSaveInstanceState` (a rotation neither loses nor repeats it); `TeachMeApp` navigates to the existing `ReviewRoute` once signed in (a pending tap waits for the login).

## Read aloud (ADR 0013, `docs/contracts/audio.md`)

- **Data.** `LessonAudio.kt` in `core:model` (manifest, engines and voices, `AudioRepository`, `ClipPlayer` interface); `AudioApi` in
  `core:network`; `DefaultAudioRepository` in `core:data`. An unknown `status` reads as `pending`; `on_request` (`AudioStatus.OnRequest`)
  is a block of an external voice that nothing queued yet (`audio.md` section 3.1). `TtsVoice.engine` is the engine of the voice
  (`local` when the server does not say); `TtsVoices.engines` lists the configured ones.
- **State.** `LessonAudioViewModel` (`feature:lesson`, a second `hiltViewModel()` of the lesson screen, same `key`): asks
  `GET /tts/voices` (feature off: nothing else is asked, no control is shown), then the manifest, again every 15 s
  while a block is `pending`; polling ends with the screen. Per block: `BlockListenState` (`Playable` / `Requestable` / `Requesting` / `Preparing` /
  `Unavailable`); blocks outside the manifest have no button. **On-demand audio** (`audio.md` sections 3.1, 6): a tap on an
  `on_request` block (or on one asked and then cancelled) sends `POST /lessons/{id}/audio/requests` (`AudioApi.requestAudio`); the
  block is "In generazione" and polled every 2 s (`requestedPollMs`) until it ends `ready` (plays if the learner still waits) or
  `failed` (plays another voice's clip if there is one, else says so); the app gives up after 60 s (`requestGiveUpMs`). Nothing is
  requested in the background: ON_STOP forgets the requests. The continuous reading waits for a requested block (`ReadingWait`)
  and skips it if it gives up. `on_request` alone does not keep the 15 s polling alive. Sample (`fixture/`) lessons have no audio.
- **Player.** `Media3ClipPlayer` (`core:data`; ExoPlayer + OkHttp data source, no redirects) behind `ClipPlayer`; created on the
  first play, released in `onCleared`. The clip URL is resolved against the stored base URL + `/api/v1` with the same
  Bearer token. Reading stops on ON_STOP, when the screen is disposed and when another block starts.
- **Per-block control** (`lesson-audio.md` sections 1, 2). `AudioListenable(block)` (`LessonAudioUi.kt`): icon-only
  `volume-2` in `inkSoft`, 48 dp; on a row below paragraphs, callouts and diagrams (the gap to the next block gives up
  16 dp, see `hasControlRowBelow`), inline at the end of headings. Playing: `square` + "Ferma" in `accent`, name "Ferma la
  lettura", `stateDescription` "In lettura". Preparing: `clock`, disabled. Unavailable: `minus-circle` + words, disabled.
  The now-playing mark is one 4 dp `accent` bar drawn in the margin (-12 to -8 dp, `drawBehind`, no fill, no reflow),
  fading in `fast`.
- **"Ascolta la lezione".** `volume-2` in `LessonTopBar` (`LessonListenAction`, left of the index; disabled "in
  preparazione" until a block has a clip; absent if the feature is off). `LessonAudioViewModel.listenToLesson(startId,
  slots)` reads in document order from the first readable block at the top (`firstSlotAtOrAfter`). `readingSlots`
  (`ReadingPlan.kt`) turns the revealed rows into `Read` / `Gate` slots and is asked again at every step: blocks without a
  clip are skipped, exercises are never read, a required unanswered exercise is a `Gate` where the reading stops
  (`LessonAudioEvent.StoppedAtExercise`: the screen scrolls to it and shows the toast). Reaching the end emits `Finished`
  (the page goes to "Continua" if hidden). Auto-scroll (`Reading` events) happens only when the block is not fully
  visible (`isFullyVisible`); a drag by the user suspends it until the reading ends.
- **`AudioStrip`** under the top bar while the continuous reading runs: "Ferma la lettura" and the speed chip.
- **Speed.** `PlaybackSpeed` (0,75 / 1 / 1,25 / 1,5) and `AudioPreferences` (a Flow) in `core:model`;
  `DataStoreAudioPreferences` in `core:data` keeps it in the device `settings` DataStore (key `audio_speed`). The chip
  cycles it; `ClipPlayer.setSpeed` sets Media3 `PlaybackParameters(speed, 1f)` at once. Applies to both reading modes.
- **Settings "Ascolto"** (`lesson-audio.md` section 4). `ListeningViewModel` + `ListeningSection.kt` in `feature:settings`, a
  second `hiltViewModel()` of `SettingsRoute`. Between "Notifiche" and "Connessione"; not drawn at all while the voice
  list has not arrived, when `available: false` or when `GET /tts/voices` fails (asked again at every ON_START). Speed:
  `TeachSegmentedSwitch` (now with per-segment descriptions and a `stacked` column mode, used from font scale 1,3) bound
  to `AudioPreferences`, saved at the tap. Engine (`lesson-audio.md` section 4.1): with two or more engines, a "Motore" group (`EngineRowUi`: local, ElevenLabs, or an unknown cloud id; "Predefinito" tag on the engine of the server's default voice) sits above the voices, and a notice says the lesson text leaves the server when the effective engine is external (and that a failing external one falls back to the local one, when configured). The engine is not stored on its own: it follows the voice, so a tap on an engine saves that engine's default voice (`ListeningViewModel.onEngineSelected`, same request as a voice tap) and the list below shows only that engine's voices (ElevenLabs ones included). Voice: radio rows of 56 dp; a tap is optimistic (`AuthApi.setTtsVoice` =
  `PUT /me/tts-voice`, answer stored through `SessionRepository.updateUser`; `AuthUser.ttsVoice` is nullable and
  persisted); on 422/409/network error the radio goes back and a toast shows (a 401 stays silent; 422 and 409 also reload
  the list). "Prova" plays `sample_url` through its own `ClipPlayer` at 1x (never the stored speed), one at a time, stops
  on ON_STOP and is released in `onCleared`; `sample_url: null` is "In preparazione", a playback error is "Non
  disponibile" until the next start. `Media3ClipPlayer` and its Hilt binding now live in `core:data` (shared by lesson and
  settings).

## Socratic mode (ADR 0022, `docs/contracts/skills.md`, `docs/design/screens/socratic-flow.md`)

The mode is per Topic (`TutoringMode`: `Socratic` / `Standard`, `Skills.kt` in `core:model`); the Topic is always the server's, nothing about it is stored on the device. Every piece below is only drawn for a ready socratic Topic.

- **Topic settings** (`topic-settings.md`). `TopicSettingsOverlay` + `TopicSettingsViewModel` + `TopicSettingsLogic.kt` in `feature:folder`: a sheet on a wide window, a full page with a large font. Mode (`ModeOption`) and target level (4 or 5, `folders-topics.md` section 1) are a draft; "Cosa cambia" (`consequences()`) says what saving would change; the save is `PATCH /topics/{id}` through the Topic repository. `MethodIntroOverlay` is the introduction to the method; only its "seen" flag is stored locally, per Topic and user. `SocraticFlowLogic.kt` decides when it opens, when the proposal toast is skipped and when the next step is read.
- **Skill map, "Cosa sai"** (`skill-map.md`, contract `skills.md` section 3). `SkillMapViewModel` + `SkillMapView.kt` (`SkillMapContent`, `SkillMapPane` from 1100 dp) + `SkillMapParts.kt` (`BranchCard`, `SkillRow`, `LevelMeter` of levels 0-5) in `feature:lesson`, hosted by `ProgressTab`. `GET /topics/{id}/skills` is read only once the Topic is ready (it can start `skill_backfill`), again on opening the tab, on return to the foreground and on `job_updated` of a decomposition. States: generating, load/prepare failure, the map (flat or branches). A `proposed` map is `SkillProposalView.kt` with the one action "Conferma le abilità" (`POST /topics/{id}/skills/confirm`).
- **Next step / guided path** (`next-step.md`, contract `skills.md` sections 9-10). `NextStepViewModel` + `NextStepCard.kt` in `feature:lesson` replace the card "Prossima lezione" of `LessonsTab` (`NextStepSlot`). `GET /topics/{id}/next-step` is the only source of the step (`NextStepKind`: confirm skills, reviews, recheck, diagnostic, lesson, branch / final assessment, wait, completed, unguided) and is read whatever tab is open, because it queues `skill_decomposition`. A way of a step (`StepVia.Chat` / `StepVia.Lesson`) is `POST .../next-step/start`. In the chat the same state is the `PathStepCard` pointer (`PathStep`: generating, proposed, stalled, failed), derived on the device by `pathStepOf`; a state change is announced politely, never the opening state.
- **Diagnostic and assessment lessons** (`assessment-lessons.md`). `LessonKind` (`Diagnostic`, `BranchAssessment`, `FinalAssessment`) in `core:model`; in `feature:lesson`: `AssessmentIntroPanel` (step 0, drawn by the app), `AssessmentPath.kt` (per-branch cycle wording, placement and what comes next), `AssessmentSummaryPane` / `AssessmentSummaryView` (closing screen: the placement, "Il tuo punto di partenza", with the levels now). Open answers of purpose `assessment` / `diagnostic` show their verdict only at the end (fixed line, `OpenAnswerBlock`).
- **Grader follow-ups** (`open_answer.md` section S2). `OpenLoop` (`sdui`, `logic/OpenLoop.kt`): only a `practice` `open_answer` of a lesson with `tutoring_mode = socratic` has follow-up turns; `OpenAnswerBlock` draws turns, the next question, the explanation or the closing state, and `AnswerInput` is shared by the first attempt and the turns (with dictation). The rubric never reaches the app.
- **Prediction and surprise checks.** `prediction` (`PredictionBlock`, `PredictionLogic`; `prediction.md`): local only, the text lives in the saved lesson state and is never sent; until it is fixed or skipped the lesson screen hides the rest of its section. A surprise check is an `open_answer` of purpose `surprise_check` (`OpenLoop.isSurpriseCheck`): one attempt, no follow-up, one neutral line after the answer.
- **Tutor sessions in chat** (design `docs/design/screens/chat.md` section 14, contract `docs/contracts/chat.md` §6). `TutorSession` / `TutorSessionMode` (`Diagnostic`, `Assessment`, `Surprise`, `Interview`, `Free`) / `TutorSessionStatus` in `core:model`, `TutorSessionApi` (`/topics/{id}/tutor-sessions`, `current`, `abandon`) and `DefaultTutorSessionRepository`. `ChatViewModel` keeps the open session; `ExamSession.kt` turns a diagnostic or assessment session that is `preparing` or `active` into `ExamSessionUi` (`ExamKind`: diagnosis, branch check, final check), drawn by `ExamSessionStrip.kt` (chip, "Abbandona" with confirmation, first-turn hint, end-of-list notice). Surprise, interview and free sessions never draw a strip (no cue). **Preparing**: the session carries `preparation_job_id` (the `assessment_preparation` job of `jobs.md`); the ViewModel finds that job in `GET .../jobs`, follows it with `job_updated`, announces "La verifica è pronta" when the session turns `active` and offers a retry when the job failed. A message sent while the backend answers `session_preparing` (`ApiFailure.SessionPreparing`) is kept in the composer and the session is read again.

## Dictation (ADR 0023 and 0024, `docs/contracts/stt.md`) - building blocks

The fields and the Settings group (`DictationCard`, `DictationViewModel` in `feature:settings`: on/off, language and, with two or more engines offered by the server, the engine choice stored in `dictation_engine`) are wired.

- **Hosts** (`core:ui`, `DictationUi.kt`): `ProvideDictation(controller, preferences)` (in `TeachMeApp`) provides `LocalDictation` (a
  `DictationHost`; null means no mic: previews, tests), draws the permission dialogs and calls `onLeftScreen()` on ON_STOP (not on
  rotation). A field calls `rememberDictationField(value, onValueChange, fieldId, singleLine, maxChars, enabled)`: it gives
  `visible` (server offers it, user did not turn it off, field not locked), `buttonState`, `busy` (recording or transcribing:
  field read-only, host primary action disabled, use `dictationBusy(fieldId)` from a parent), `Panels()` (strip, §7 notice, §5 info
  line) and applies the transcript with `insertDictation` + `acknowledgeInserted()`. A field that leaves the composition drops its
  recording.
- **With the mic**: `ChatComposer`, `AnswerInput` (open answer, its follow-up turns, prediction). `TeachTextField(dictation = ...)` is
  opt-in and ignored for password/URL/number/e-mail keyboards and any visual transformation; no current caller enables it
  (login, settings, glossary search, `TeachInputDialog`, fill-blank gaps are all excluded).
- **Read-aloud**: `LessonAudioViewModel` stops playback on `ReadAloudCoordinator.stopRequests`; the "Ascolta" buttons and the top bar
  volume control are disabled while any field records (`dictationBusyAnywhere()`). `MainViewModel` refreshes the capability at
  sign-in and on return to the foreground.

- **Model** (`core:model`, `Stt.kt`, `DictationController.kt`): `SttRepository`, `SttCapability`, `SttError` (+ `ApiFailure.sttError`: the
  stt codes arrive as `ApiFailure.Unexpected` carrying the `ApiError`), `SttEngine` (`effectiveEngine`/`validChoice`: the
  user's engine choice, else the server default), `DictationPreferences` (enabled, language, engine,
  intro seen), `AudioRecorder` (interface), `WavEncoder`, `ReadAloudStopper`/`ReadAloudCoordinator`, and the
  `DictationController` state machine (`DictationState`: `Idle`, `RequestingPermission`, `Recording`, `Transcribing`,
  `Inserted`, `Error`). One per app (Hilt singleton, main-thread scope); the audio for a retry stays in memory only.
- **Network/data**: `SttApi` (`GET /stt`, `POST /stt/transcriptions`, raw `audio/wav` body); `DefaultSttRepository` keeps the last
  known capability in memory (a failed refresh keeps it); `DataStoreDictationPreferences` (device `settings` store, keys
  `dictation_enabled` default on, `dictation_language`, `dictation_engine` (null = server default), `dictation_intro_seen`); `AndroidAudioRecorder` (`AudioRecord`, 16 kHz
  mono PCM16, one pre-sized array, WAV header at stop, hard stop at 120 s, transient audio focus, level 0..1 for the meter).
- **Design system**: `DictationButton` (`DictationButtonState`), `DictationRecordingStrip`, `DictationTranscribingStrip`,
  `insertDictation` (pure insertion rules, returns the new `TextFieldValue`), icons `Mic`/`MicOff`.
- **core:ui**: `rememberMicrophonePermission(introSeen, onIntroAccepted)` (first-use explanation, rationale, settings dialog).
- `RECORD_AUDIO` is in the manifest (microphone `uses-feature` not required).

## Voice call adapter (project backend)

- `call/BackendVoiceConversation` implements `VoiceConversation` on `CallConnection` (WebSocket to the backend,
  `call_id` from the start answer, Bearer token and `X-App-Version`). `VoiceModule` (`CallVoiceFactory`) makes one
  connection, detector, microphone, player and `Dispatchers.Main.immediate` scope per call.
- `mode` is Speaking while the teacher's audio plays; `teacherLevel` comes from `TeacherLevelMeter`, a tap on the
  player's audio sink read at the playback position; `learnerLevel` comes from the end-of-utterance detector.
- `end(afterSpeech = true)` keeps the connection open until the backend's `end` (which arrives once the speech has
  played), giving up after 10 s without teacher audio or 60 s in all.
- `CallSession` fails a connection not open after 20 s (`CONNECT_TIMEOUT`). A `401` on the upgrade goes to
  `UnauthorizedHandler`. The `turn_failed` event is ignored.
- The start answer is `call_id`, `started_at`, `max_duration_seconds` and the month figures. The end request has no
  body (the backend measures the duration) and is retried on network and 5xx errors.
- The app asks for RECORD_AUDIO before `startCall()`; the adapter does not.

### Abandonment guards (`calls.md` section 6.2, `CallSession`)

- One guard job at a time, on the session scope (virtual time in tests); durations are constructor parameters (companion
  constants). "Learner speech" is `callSpeakerOf` = Learner (the bar's definition); a self-mute does not stop the timer.
- **Active:** 2 min without learner speech sends `[silence_check]`, 1 min more `[silence_timeout]`. Speech restarts the
  2-minute window (not after the timeout). **Paused:** no silence guard; after 10 min the app opens the mic (keeping the
  learner's choice to restore at the end of the pause) and sends `[pause_check] block=<id>` (`pauseCheckAsked`, bar text
  «Il professore ti chiede se vuoi continuare»); the phase stays Paused. 1 min later `[pause_timeout] block=<id>`; speech
  after the check restarts the 10 minutes (mic stays open).
- 20 s after a `*_timeout` the app ends the call itself (`Silence` / `PausedTimeout`); the teacher's `end_call` wins if first.
  Resuming from the pause starts a fresh silence window; `finish()` cancels the guard.

### Call notification (`lesson-call.md` section 14, `call/ActiveCall.kt`, `call/CallForegroundService.kt`)

- `CallForegroundService` (`feature:lesson`, manifest merged into the app: `foregroundServiceType="microphone"`, permissions
  `FOREGROUND_SERVICE` and `FOREGROUND_SERVICE_MICROPHONE`) runs while the call is Connecting, Active or Paused
  (`callNeedsForeground`, `foregroundAction`) and stops on Ended/Error and on `LessonCallController.release()`. It is
  started from the learner's tap (foreground); a refused start (`IllegalStateException` such as
  `ForegroundServiceStartNotAllowedException`, `SecurityException`) is swallowed: the call goes on without the notification.
- Ongoing, silent notification on its own low-importance channel `call` (id 7002): title «In chiamata con il professore»,
  body the lesson title (fallback «Il microfono è attivo»), small icon `ic_notification_call`. Tap opens the app (package
  launcher intent, single top); the action «Termina chiamata» / "End call" ends the call like the bar's «Termina», no confirmation.
- `ActiveCall` is the process-wide registry (plain `object`, no Activity): `AndroidCallPresence` (Hilt singleton, bound as
  `CallPresence` and injected into `LessonViewModel`) registers the controller's `endCall` there; the service's end action calls
  `ActiveCall.requestEnd()`. It lives in `feature:lesson` so it needs neither `app` nor `MainActivity`.
- **Ownership.** Each registration has an owner (the lesson's `LessonCallController`, via `CallPresenceCoordinator`): only the owner
  can update or stop it, a newer call replaces an older one, and a late `release` of an old lesson leaves the newer call and its
  service alone, so the notification's End action always ends the newest call. The service always calls `startForeground` first
  and only then removes itself when no call is active (`ForegroundServiceDidNotStartInTimeException`).

### Call bar and start flow (`lesson-call.md`)

- **Entry point.** `LessonTopBar(onCall = ...)`: the `phone` button «Chiama il professore» (48 dp), left of the queue indicator, only when `LessonViewModel.callAvailability.available`, the lesson is Ready and no call is on the bar (`callButtonVisible`: hidden in Connecting, Active and Paused; back after Ended and Error). Offline (`deviceIsOnline`) the tap shows the toast «Serve la connessione per chiamare il professore.».
- **Start flow.** `rememberCallStartFlow` (`call/CallStartFlow.kt`): offline toast, then the microphone dialogs (`rememberMicrophonePermission(purpose = MicPurpose.Call)`; own per-device flag `DictationPreferences.callIntroSeen`, stored as `call_intro_seen_v2` so that devices which accepted the older text see the current one once, the system-dialog flag is shared with dictation), then the notification permission (`POST_NOTIFICATIONS`, Android 13+, via `rememberNotificationPermissionRequest` from `core:ui`; asked once per lesson screen when not granted, because without it the call notification and its «Termina chiamata» action are invisible; a refusal never blocks the call), then, only when `overThreshold`, the monthly warning (`TeachConfirmDialog(focusConfirm = true)`, shown once per lesson session after it is accepted), then `LessonViewModel.startCall()`. The first-call dialog also appears when the microphone is already granted (for dictation), and names who receives the data (`CallProvidersSource`: `GET /stt` default engine, the remote engine of `GET /tts/voices`, the user's LLM provider; loaded with the availability; anything unknown is described, not named; a local transcription engine is said to stay on the server). «Richiama» and «Riprova» on the strips run the same flow. «Termina» → `endCall()`: the lesson stays where it is and the Ended strip shows; «Chiudi» → `dismissCall()`.
- **During a call.** The controller holds `ReadAloudCoordinator` (`holdForCall` from the tap until Ended or Error): read-aloud stops before the connection opens, the «Ascolta» controls are disabled (the hold lasts until the conversation has closed, goodbye included; a tap on a disabled control says why in a toast), and `DictationController` ends a recording in progress (it is still transcribed) and refuses new ones (`DictationButtonState.CallActive`).
- **30-minute limit.** Counted from the connection, pauses included. `CallSession` sends `[time_limit]`, stops the abandonment guards, and ends the call itself 20 s later if the teacher's `end_call` has not arrived.
- **No reconnect.** A dropped connection is the Error state; «Riprova» starts a new call.
- **Bar.** `call/CallBar*.kt` drawn by `CallBarHost`; tests in `CallBarUiTest` (compact and expanded, Paused, End) and `CallStartFlowTest`.

## Design tokens

`docs/design/tokens.json` is the source of truth. `core/designsystem/.../GeneratedTokens.kt` is generated:

```
python3 -I tools/generate_tokens.py
```

`TokensMatchJsonTest` fails when the file is stale. Icons are imported with
`python3 -I tools/import_lucide_icons.py`.

## Cleartext HTTP

`app/src/main/res/xml/network_security_config.xml` allows `http://` on purpose: the backend is reached
over Tailscale/LAN, usually without TLS (see ADR 0001). Remove it if the backend is ever exposed publicly.

## Release build

```
./gradlew assembleRelease          # app/build/outputs/apk/release/
```

R8 (minify + resource shrinking) is on. `app/proguard-rules.pro` keeps the generated kotlinx.serialization serializers
of the app's own classes (SDUI blocks, API DTOs, routes); the libraries ship their own consumer rules. Debug-only
tools (sample lesson fixtures, the "lezioni di esempio" section in Settings) are not in the release APK.

### Signing

The release build reads `android/keystore.properties` (git-ignored, see `keystore.properties.example`; keys
`storeFile`, `storePassword`, `keyAlias`, `keyPassword`; `storeFile` is relative to `android/` or absolute).
**Without that file the build still succeeds but the APK is unsigned** (`app-release-unsigned.apk`, not installable)
and Gradle prints a warning. Never commit the keystore or the properties file.

Create a keystore once (keep a backup: with a new key the app cannot be updated, only reinstalled):

```
keytool -genkeypair -v -keystore teachme-release.jks -alias teachme \
  -keyalg RSA -keysize 4096 -validity 10000
cp keystore.properties.example keystore.properties   # then fill in the passwords
./gradlew assembleRelease                            # -> app-release.apk, signed
adb install -r app/build/outputs/apk/release/app-release.apk
```

Check the signature with `apksigner verify --print-certs app/build/outputs/apk/release/app-release.apk`.

### Release signing in CI

`.github/workflows/android-release.yml` builds `assembleRelease`, checks it with `apksigner verify --print-certs` and
uploads `teach_me-<versionName>.apk` with its `.sha256` as the artifact `teach_me-release-apk` (kept 14 days). It never
runs on pull requests. Two triggers:

- manual (*Actions > android-release > Run workflow*): the artifact only;
- a pushed tag `v<versionName>`: the same build, then a GitHub Release for that tag with the APK and its checksum
  attached and notes generated from the commits. The tag must match `versionName` in `app/build.gradle.kts`, or the run
  fails before building; a tag with a suffix (`v0.2.0-beta.1`) gives a pre-release.

To publish a version: raise `versionCode` and `versionName`, commit, then `git tag v0.2.0 && git push origin v0.2.0`. Without `keystore.properties`, Gradle reads the signing data from environment
variables instead (`app/build.gradle.kts`): `TEACHME_KEYSTORE_FILE` (path), `TEACHME_KEYSTORE_PASSWORD`,
`TEACHME_KEY_ALIAS`, `TEACHME_KEY_PASSWORD`. If `keystore.properties` exists it wins.

Repository secrets to add (*Settings > Secrets and variables > Actions*), all four required:

| Secret | Content |
|---|---|
| `ANDROID_KEYSTORE_BASE64` | the release keystore, base64 on one line: `base64 -w0 teachme-release.jks` |
| `ANDROID_KEYSTORE_PASSWORD` | the keystore password (`storePassword`) |
| `ANDROID_KEY_ALIAS` | the key alias (`keyAlias`, e.g. `teachme`) |
| `ANDROID_KEY_PASSWORD` | the key password (`keyPassword`) |

The workflow decodes the keystore into the runner's temp directory, removes it at the end, passes the secrets only to the
steps that need them and never prints them. A missing secret fails the run with a message naming it.

The backend is reached over `http://<tailscale-ip>:8080`; cleartext is allowed by the network security config in
release too (see below).

## Third-party licenses

The list shown in Settings > "Licenze open source" is `feature/settings/src/main/assets/licenses.json`, kept by hand:
update it when `gradle/libs.versions.toml` changes.


- Icons: [Lucide](https://lucide.dev), ISC License, Copyright (c) Lucide Icons and Contributors.
  Each imported drawable carries the notice.
- Fonts (SIL Open Font License 1.1, from Google Fonts, variable TTF in `res/font`): Inter, Literata,
  JetBrains Mono.
- Libraries: Apache 2.0 (AndroidX incl. Media3, Ktor, OkHttp, Dagger/Hilt, kotlinx).
