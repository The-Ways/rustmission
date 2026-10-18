//! The modal dialogs (FR-070 - FR-078, FR-095).

pub mod add;
pub mod certificate;
pub mod confirm;
pub mod label;
pub mod limits;
pub mod location;
pub mod tracker;

use dioxus::prelude::*;

use crate::state::{AppState, Modal};

pub use add::AddDialog;
pub use certificate::CertificateDialog;
pub use confirm::ConfirmDialog;
pub use label::LabelDialog;
pub use limits::{LimitsDialog, RatioDialog};
pub use location::LocationDialog;
pub use tracker::TrackerRemoveDialog;

/// Draw whichever modal the state says is open (FR-070).
#[component]
pub fn ModalHost() -> Element {
    let state = use_context::<AppState>();
    let modal = state.modal.read().clone();

    match modal {
        None => rsx! {},
        Some(Modal::Location { ids }) => rsx! { LocationDialog { ids } },
        Some(Modal::Label { ids }) => rsx! { LabelDialog { ids } },
        Some(Modal::SpeedLimits { ids }) => rsx! { LimitsDialog { ids } },
        Some(Modal::Ratio { ids }) => rsx! { RatioDialog { ids } },
        Some(Modal::RemoveWithData { ids }) => rsx! { ConfirmDialog { ids } },
        Some(Modal::Add { source, advanced }) => {
            rsx! { AddDialog { source, advanced } }
        }
        Some(Modal::TrackerRemove { id, url }) => {
            rsx! { TrackerRemoveDialog { id, url } }
        }
        Some(Modal::CertificateTrust {
            server_id,
            description,
        }) => {
            rsx! { CertificateDialog { server_id, description } }
        }
    }
}
