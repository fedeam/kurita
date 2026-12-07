//! Every bound and vocabulary the parse copies from kausa's ADR 0028 point 2 and kausa's code,
//! pinned in one place: a change to any of them fails here first.

use std::collections::HashSet;

use crate::decision::MAX_RECORD_INTEGER;
use crate::incidents::vocabulary::{CONTROLLER_KINDS, DETECTIONS, MISSING_CODES, REGARDING_KINDS};
use crate::incidents::{
    API_VERSION, AT_CAP_LABEL, FACT_REASONS, IGNORED_METRIC, KIND, LOG_INTERVAL, MAX_GENERATION,
    MAX_MISSING, MAX_NAME_SECONDS, MAX_PODS_NOW, MAX_PODS_SEEN, NOT_INSTALLED, Reason,
    SKIPPED_FIELDS_METRIC, SOURCE_READY_METRIC, TOO_OLD_LABEL,
};
use crate::remediation::{MAX_API_VERSION, MAX_KIND};

fn texts<T>(table: &[(&'static str, T)]) -> Vec<&'static str> {
    table.iter().map(|(text, _)| *text).collect()
}

#[test]
fn the_bounds_copied_from_kausa() {
    assert_eq!(API_VERSION, "kausa.fedeam.com/v1alpha1");
    assert_eq!(KIND, "Incident");
    assert_eq!(MAX_PODS_SEEN, 100);
    assert_eq!(MAX_PODS_NOW, 1_000_000);
    assert_eq!(MAX_MISSING, 2);
    assert_eq!(MAX_GENERATION, 9_223_372_036_854_775_807);
    assert_eq!(MAX_RECORD_INTEGER, 9_007_199_254_740_992);
    assert_eq!(MAX_API_VERSION, 253);
    assert_eq!(MAX_KIND, 63);
    // kurita's own: the name's 10 digits (0008 points 1 and 2), the log's minute (0008 point 1).
    assert_eq!(MAX_NAME_SECONDS, 9_999_999_999);
    assert_eq!(LOG_INTERVAL, 60);
}

#[test]
fn the_vocabularies_copied_from_kausa() {
    let detections: Vec<String> = (1..=14).map(|n| format!("D{n:03}")).collect();
    assert_eq!(texts(&DETECTIONS), detections);
    assert_eq!(
        texts(&CONTROLLER_KINDS),
        ["ReplicaSet", "Job", "StatefulSet", "DaemonSet", "Other"]
    );
    assert_eq!(
        texts(&REGARDING_KINDS),
        [
            "Job",
            "ReplicaSet",
            "StatefulSet",
            "DaemonSet",
            "CronJob",
            "PersistentVolumeClaim",
            "HorizontalPodAutoscaler"
        ]
    );
    assert_eq!(
        texts(&MISSING_CODES),
        ["owner-lookup-failed", "revision-lookup-failed"]
    );
}

#[test]
fn the_fact_reasons_copied_from_kausa() {
    // kausa's `src/fact.rs`, `fn reasons`, lines 28-68, at commit `62cfcce`, as at `25e048d`.
    let pinned = [
        "CrashLoopBackOff",
        "Error",
        "ErrImagePull",
        "ImagePullBackOff",
        "InvalidImageName",
        "ErrImageNeverPull",
        "OOMKilled",
        "CreateContainerConfigError",
        "CreateContainerError",
        "RunContainerError",
        "Unschedulable",
        "SchedulerError",
        "Unhealthy",
        "FailedMount",
        "FailedAttachVolume",
        "BackoffLimitExceeded",
        "DeadlineExceeded",
        "PodFailurePolicy",
        "MaxFailedIndexesExceeded",
        "FailedIndexes",
        "Evicted",
        "FailedCreatePodSandBox",
        "FailedCreate",
        "ProvisioningFailed",
        "FailedGetResourceMetric",
        "FailedGetContainerResourceMetric",
        "FailedGetPodsMetric",
        "FailedGetObjectMetric",
        "FailedGetExternalMetric",
        "FailedComputeMetricsReplicas",
        "FailedGetScale",
        "ProgressDeadlineExceeded",
    ];
    assert_eq!(FACT_REASONS.len(), 32);
    assert_eq!(FACT_REASONS, pinned);
    let distinct: HashSet<&str> = FACT_REASONS.into_iter().collect();
    assert_eq!(distinct.len(), FACT_REASONS.len());
}

#[test]
fn the_names_of_the_metrics_and_the_log() {
    assert_eq!(IGNORED_METRIC, "kurita_incidents_ignored_total");
    assert_eq!(
        SKIPPED_FIELDS_METRIC,
        "kurita_incident_fields_skipped_total"
    );
    assert_eq!(SOURCE_READY_METRIC, "kurita_incident_source_ready");
    assert_eq!(
        NOT_INSTALLED,
        "kausa's Incident resource is not installed: install kausa with incidents.enabled=true"
    );
    let labels: Vec<&str> = Reason::ALL.into_iter().map(Reason::label).collect();
    assert_eq!(
        labels,
        [
            "version",
            "metadata",
            "schema",
            "vocabulary",
            "name",
            "rule"
        ]
    );
}

#[test]
fn the_ledgers_labels_differ_from_the_parses() {
    assert_eq!(TOO_OLD_LABEL, "too-old");
    assert_eq!(AT_CAP_LABEL, "at-cap");
    let mut all: HashSet<&str> = Reason::ALL.into_iter().map(Reason::label).collect();
    assert!(all.insert(TOO_OLD_LABEL));
    assert!(all.insert(AT_CAP_LABEL));
    assert_eq!(all.len(), Reason::ALL.len() + 2);
}
