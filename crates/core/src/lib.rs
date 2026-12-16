pub mod compat;
pub mod endpoints;
pub mod error;
pub mod game;
pub mod pe;

pub use compat::{
    check_item, CompatibilityReport, CompatibilityWarning, ItemCompatibilityInput, PackTable,
    RequiredPack, Severity,
};
pub use endpoints::Endpoints;
pub use error::{AppError, ErrorCode};
pub use game::{detect_game, GameInfo, GameProbeOptions, GameVersion};
