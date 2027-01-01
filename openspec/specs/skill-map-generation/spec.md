# skill-map-generation Specification

## Purpose

Defines how the preparation of a topic's skill map starts, how it recovers when its job was lost, and what the learner sees while it runs, when it has not started and when it failed.

## Requirements

### Requirement: Generating state and job are stored together
When the system starts preparing a skill map, it SHALL store the generating state of the topic and the job that prepares the map as one atomic change. If the change does not complete, the topic SHALL keep its previous state and no job SHALL be stored.

#### Scenario: Preparation starts
- **WHEN** the preparation of a topic's skill map starts
- **THEN** the topic is generating
- **AND** a queued job for its skill map exists

#### Scenario: Job cannot be stored
- **WHEN** storing the job fails
- **THEN** the topic keeps the state it had before
- **AND** no job is stored

#### Scenario: Client goes away during the start
- **WHEN** the request that starts the preparation is cancelled at any moment
- **THEN** the topic is either generating with its job stored, or unchanged with no job

#### Scenario: A job of the same kind is already active
- **WHEN** a confirmed mission change starts a new preparation while a job of the same kind is still active for the topic
- **THEN** the topic is generating
- **AND** no second job is stored

### Requirement: Recovery of a generating topic without a job
When the skill map or the next step of a ready topic is read, and the topic is generating but never had a skill map job, the system SHALL start one. Concurrent reads SHALL start at most one job.

#### Scenario: Stuck topic is read
- **WHEN** a ready topic is generating, has never had a skill map job, and its map or next step is read
- **THEN** one skill map job is queued
- **AND** the response carries the id of that job where it reports the preparation

#### Scenario: Concurrent reads of a stuck topic
- **WHEN** several reads of the same stuck topic arrive together
- **THEN** exactly one skill map job is stored

#### Scenario: Research still running
- **WHEN** the topic is generating without a skill map job and its research job is queued or running
- **THEN** the read starts no job

### Requirement: Reads do not repeat a job that exists
A read SHALL NOT start the recovery of a topic that already had a skill map job, whatever the status of that job. A failed job SHALL wait for the learner's retry.

#### Scenario: Job queued or running
- **WHEN** a generating topic has a queued or running skill map job and is read
- **THEN** no other job is stored

#### Scenario: Job failed
- **WHEN** a generating topic's skill map job failed and the topic is read
- **THEN** no other job is stored
- **AND** the failed job can still be retried by the learner

### Requirement: No start without a usable model key
When the topic's owner has no model key or has used up their budget, a read SHALL write nothing. The first read after the key or the budget is available again SHALL start the preparation.

#### Scenario: Stuck topic without a key
- **WHEN** a generating topic that never had a skill map job is read and its owner has no model key
- **THEN** the topic does not change and no job is stored

#### Scenario: Key added later
- **WHEN** the owner adds a model key and the topic is read again
- **THEN** one skill map job is queued

### Requirement: Lessons tab shows a preparation that has not started
In the Lessons tab, when the next step is waiting for the skill map and no job exists after the app's bounded re-reads, the next step card SHALL say that the preparation has not started, SHALL NOT show a spinner, and SHALL offer a retry that reads the next step again.

#### Scenario: No job after the re-reads
- **WHEN** the next step is still waiting for the skill map with no job after the app's re-reads
- **THEN** the card says that the map has not started yet and what to check
- **AND** it shows a retry button and no spinner

#### Scenario: Retry starts the preparation
- **WHEN** the learner presses retry and the next step now reports a job
- **THEN** the card shows that the topic is being broken down into skills

#### Scenario: Retry changes nothing
- **WHEN** the learner presses retry and the next step still reports no job
- **THEN** the card keeps saying that the map has not started yet

### Requirement: Lessons tab shows a failed preparation
In the Lessons tab, when the job behind the awaited skill map failed, the next step card SHALL say that the preparation failed and that it can be retried from the map, and SHALL NOT show a spinner.

#### Scenario: Job failed
- **WHEN** the next step is waiting for the skill map and its job failed
- **THEN** the card says that the topic could not be broken down and that the retry is on the map
- **AND** the map can be opened from the Lessons tab

#### Scenario: Job retried from the map
- **WHEN** the learner retries the job from the map and returns to the Lessons tab
- **THEN** the card shows that the topic is being broken down into skills

### Requirement: Spinner only while a preparation is expected
In the Lessons tab, the next step card SHALL show the spinner for the skill map while its job is queued or running, and during the app's bounded re-reads when no job is known yet.

#### Scenario: Job running
- **WHEN** the next step is waiting for the skill map and its job is queued or running
- **THEN** the card shows the spinner and says that the learner can leave the app
