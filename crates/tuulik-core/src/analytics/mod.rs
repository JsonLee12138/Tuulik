//! Analysis ledger recording, user behavior signal ingestion, cost/hit-rate
//! window statistics, and 365-day ledger archival (`JSO-388`).

pub mod dto;
pub mod ledger;
pub mod stats;

pub use self::dto::{
    AnalysisStatsDto, GetAnalysisStatsRequest, MessageBehaviorAction,
    RecordMessageBehaviorRequest, RecordMessageBehaviorResponseDto,
};
pub use self::ledger::{
    DEFAULT_LEDGER_RETENTION_DAYS, LedgerArchiveOutcome, MessageBehaviorRecord,
    RichAnalysisRecord,
};
pub use self::stats::{
    DEFAULT_FALLBACK_L2_TOKENS_PER_MESSAGE, DEFAULT_STATS_WINDOW_DAYS,
    MAX_STATS_WINDOW_DAYS, MIN_STATS_WINDOW_DAYS,
};
