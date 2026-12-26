//! Data-management DTO re-export shim: the types live in
//! `foundation::data_dto`; this module keeps
//! `kasirmu_bridge::data::dto::*` resolving. `RestoreRequest` stays
//! crate-private here: it is the on-disk boot-path record, not IPC surface.

pub(crate) use foundation::data_dto::RestoreRequest;
pub use foundation::data_dto::{
    BackupResult, BackupStatus, ExportDataArgs, ExportDataResult, ImportDataArgs, ImportDataResult,
    ImportPreviewArgs, ImportPreviewResult, ListRestoreCandidatesResult, RestoreCandidate,
    RestorePrepareArgs, RestorePrepareResult, RestoreStatus,
};
