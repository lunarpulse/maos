//! Story 39.6 — the one consent entry of the outside faces (A2A and MCP): a request is a peer-authored frame from
//! the caller to the public alias, admitted by the shared chain of [`A2ARouterCore::admit_external`]. A denial is
//! journaled as a rupture row before it is returned, whichever face asked.

use maos_a2a_core::cohort::ConsentRuptureSink;
use maos_a2a_core::{
    A2ARouterCore, ConsentAllowlists, ConsentRefusalKind, ExternalPeerConsent, InMemoryTofuPinStore,
};
use maos_domain::frame::{
    ConsentEnvelope, ConsentRecall, FrameAddress, FramePayload, IacFrame, PosturePreferences,
    TaskAssignPayload,
};
use maos_domain::invariants::i1::IntentClass;
use maos_domain::invariants::i13::IntentLineage;
use maos_domain::invariants::i3::FrameOrigin;
use maos_domain::invariants::i8::A2AIntent;
use maos_spirit_abi::identity::{FrameKind, HostId, SpiritId};
use smallvec::smallvec;
use std::sync::Arc;

/// Which face a caller authenticated at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReachFace {
    A2a,
    Mcp,
}

pub struct ReachAuthority {
    core: A2ARouterCore,
}

impl ReachAuthority {
    /// `rupture` is the primary Transparency Log's rupture sink: a denial is journaled through it before it is
    /// returned, and without a working sink a denial is `RuptureFailed`, never a silent refusal.
    pub async fn new(rupture: Arc<dyn ConsentRuptureSink>) -> Self {
        // No cohort peer is configured: the external entry needs neither peers nor pins.
        let core = A2ARouterCore::new(Vec::new(), Arc::new(InMemoryTofuPinStore::new()));
        core.install_rupture_sink(rupture).await;
        Self { core }
    }

    /// Whether `caller` may use `intent` on `alias`. `granted` is what the operator accepts from this caller on
    /// this alias: empty for an alias the Host does not expose, so it is denied like any other.
    ///
    /// # Errors
    /// The shared chain's refusal; nothing was minted.
    // maos-control: reach_authority
    pub async fn admit(
        &self,
        face: ReachFace,
        caller: &str,
        alias: &str,
        granted: &ConsentAllowlists,
        intent: &'static str,
    ) -> Result<(), ConsentRefusalKind> {
        let frame = consent_frame(face, caller, alias, intent);
        self.core
            .admit_external(
                ExternalPeerConsent {
                    peer: caller,
                    allowlists: granted,
                },
                &frame,
            )
            .await
            .map_err(|refusal| refusal.kind)
    }
}

/// The consent subject of one request: a peer-authored frame from the peer to the PUBLIC
/// alias (never the Spirit id), carrying only the intent. No request text is ever in it, so
/// the rupture row of a denial holds the peer name, the alias and the intent only.
fn consent_frame(face: ReachFace, peer: &str, alias: &str, intent: &'static str) -> IacFrame {
    let from = FrameAddress {
        spirit_id: SpiritId::from(peer),
        host_id: Some(HostId(match face {
            ReachFace::A2a => format!("a2a:{peer}"),
            ReachFace::Mcp => format!("mcp:{peer}"),
        })),
        role: None,
    };
    let now_ns = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    IacFrame {
        frame_id: ulid::Ulid::new().to_bytes(),
        timestamp_ns: now_ns,
        logical_clock: 0,
        from: from.clone(),
        to: smallvec![FrameAddress {
            spirit_id: SpiritId::from(alias),
            host_id: None,
            role: None,
        }],
        kind: FrameKind::TaskAssign,
        intent: if intent.ends_with(":read") {
            IntentClass::Readonly
        } else {
            IntentClass::Standard
        },
        payload: FramePayload::TaskAssign(TaskAssignPayload {
            goal: intent.to_owned(),
            scope: Vec::new(),
            success_criteria: String::new(),
            posture_preferences: PosturePreferences::default(),
            prior_distillate_ref: None,
        }),
        auto_marker: FrameOrigin::SpiritAuto,
        consent_envelope: Some(ConsentEnvelope {
            consent_id: ulid::Ulid::new().to_bytes(),
            granter: from,
            timestamp_ns: now_ns,
            intent_class: Some(A2AIntent::new(intent)),
            valid_until_ns: None,
            recall: ConsentRecall::Full,
        }),
        intent_lineage: IntentLineage::new(vec![A2AIntent::new(intent)]),
    }
}
