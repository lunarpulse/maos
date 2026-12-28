//! Yank decisions and running-promotion observation. The quarantine policy records a durable
//! hold for the yanked identity and fences every live Spirit of it through the kernel's sticky
//! FR13 fence (20-1b KQ1; later-registry-quarantine-closure D-LRQC-01/02).
use crate::quarantine::{Hold, QuarantineGate};
use maos_domain::invariants::i3::FrameOrigin;
use maos_domain::ports::registry::{RegistryError, SignedPackage, YankEntry, YankOrigin};
use maos_kernel_core::capability::CapabilityRegistryAdapter;
use maos_kernel_core::iac::transparency_log::{FrameKind, TransparencyLogAdapter};
use maos_kernel_core::scheduler::{control_block::ScbLifecycleState, SpiritSchedulerAdapter};
use maos_registry::yank::{YankDisposition, YankObserver, YankPolicy, YankPolicyOutcome};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub struct YankRuntime {
    capability: Arc<CapabilityRegistryAdapter>,
    tl: Arc<TransparencyLogAdapter>,
    scheduler: Arc<SpiritSchedulerAdapter>,
    applier: Arc<maos_kernel_core::revocation::RevocationApplier>,
    policy: YankPolicy,
    observed: Mutex<BTreeMap<(String, String, String), bool>>,
    /// sequence -> hash of the last journaled rejection reason (bounded).
    rejected: Mutex<BTreeMap<u64, u64>>,
    registry_uri: String,
    clock: fn() -> Result<u64, String>,
    gate: Option<Arc<QuarantineGate>>,
    /// The `<key>:<nonce>` of every signed authorization applied from this registry, and whether
    /// the set is persisted beside the cursor ([`Self::with_applied_store`]).
    applied: Mutex<(std::collections::BTreeSet<String>, bool)>,
}
impl YankRuntime {
    pub fn new(
        capability: Arc<CapabilityRegistryAdapter>,
        tl: Arc<TransparencyLogAdapter>,
        scheduler: Arc<SpiritSchedulerAdapter>,
        applier: Arc<maos_kernel_core::revocation::RevocationApplier>,
        policy: YankPolicy,
        registry_uri: String,
    ) -> Self {
        Self {
            capability,
            tl,
            scheduler,
            applier,
            policy,
            observed: Mutex::new(BTreeMap::new()),
            gate: None,
            rejected: Mutex::new(BTreeMap::new()),
            registry_uri,
            clock: maos_registry::yank_auth::now_unix_ms,
            applied: Mutex::new((Default::default(), false)),
        }
    }
    /// Keep the applied set beside the yank cursor, and start from what a previous run recorded.
    /// Without a resolvable path the set stays in memory (the cursor falls back the same way).
    pub fn with_applied_store(self) -> Self {
        match maos_registry::yank::load_applied(&self.registry_uri) {
            Ok(set) => *self.applied.lock().unwrap_or_else(|e| e.into_inner()) = (set, true),
            // A torn record is not trusted and not fatal: start empty, and rewrite it on the
            // next mark, so replay protection resumes instead of staying silently off.
            Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
                eprintln!("yank applied set is damaged ({error}); starting empty and rewriting it");
                *self.applied.lock().unwrap_or_else(|e| e.into_inner()) =
                    (Default::default(), true);
            }
            Err(error) => {
                eprintln!("yank applied set unavailable; keeping it in memory only: {error}")
            }
        }
        self
    }
    /// Whether `entry` (a verified authorization `id`) is a repeat of one already applied: a
    /// replay of a signed entry under a new sequence must not re-impose a hold the operator
    /// released. It is ignored only while its hold still exists or the release was recorded; a
    /// lost or restored holds file rebuilds the hold, and so does a yank first seen under a
    /// policy that held nothing.
    fn already_applied(&self, id: &str, entry: &YankEntry) -> Result<bool, RegistryError> {
        let applied = self
            .applied
            .lock()
            .map_err(|e| RegistryError::Transport(e.to_string()))?
            .0
            .contains(id);
        let (spirit, version) = (entry.spirit_id.as_str(), entry.version.as_str());
        Ok(applied
            && self.gate.as_ref().is_some_and(|gate| {
                gate.has_hold(spirit, version) || gate.was_released(spirit, version)
            }))
    }
    /// Record `id` as applied, durably first: a failed write leaves it unrecorded, so the
    /// (idempotent) effect is retried rather than the entry being lost.
    fn mark_applied(&self, id: String) -> Result<(), RegistryError> {
        let mut applied = self
            .applied
            .lock()
            .map_err(|e| RegistryError::Transport(e.to_string()))?;
        let (set, persistent) = &mut *applied;
        if *persistent {
            let mut next = set.clone();
            next.insert(id.clone());
            maos_registry::yank::save_applied(&self.registry_uri, &next)
                .map_err(|e| RegistryError::Transport(e.to_string()))?;
        }
        set.insert(id);
        Ok(())
    }
    /// Durable holds: a quarantine outcome persists `(spirit_id, version)` before it fences.
    pub fn with_quarantine(mut self, gate: Arc<QuarantineGate>) -> Self {
        self.gate = Some(gate);
        self
    }
    pub fn with_clock(mut self, clock: fn() -> Result<u64, String>) -> Self {
        self.clock = clock;
        self
    }
    fn record(&self, label: &str, value: &impl serde::Serialize) -> Result<(), RegistryError> {
        let bytes =
            serde_json::to_vec(value).map_err(|e| RegistryError::Transport(e.to_string()))?;
        let _logged = self.tl.insert_frame_event(
            FrameKind::SpiritRevoked,
            0,
            None,
            label,
            &bytes,
            FrameOrigin::Kernel,
        );
        Ok(())
    }
    fn policy_request(
        &self,
        pkg: &SignedPackage,
        origin: YankOrigin,
        cause: &str,
        pid: Option<u32>,
    ) -> Result<YankPolicyOutcome, RegistryError> {
        let (name, version) = (pkg.spirit_id.as_str(), pkg.version.as_str());
        let publisher = hex::encode(pkg.publisher_pubkey);
        let outcome = self.policy.outcome();
        // This durable record precedes the effect.
        self.record(
            "registry-yank-policy",
            &serde_json::json!({
                "spirit_id": name, "version": version, "origin": origin, "publisher": publisher,
                "cause": cause, "outcome": outcome,
                "artifact_sha256": hex::encode(<sha2::Sha256 as sha2::Digest>::digest(&pkg.artifact_bytes)),
                "quarantine_effect": "durable-hold-and-sticky-fence-on-matched-live-spirit",
            }),
        )?;
        if outcome == YankPolicyOutcome::AutoRevokeRequested {
            let crl = local_yank_crl(name, version, cause).map_err(RegistryError::Transport)?;
            let result = tokio::task::block_in_place(|| {
                tokio::runtime::Handle::current().block_on(self.applier.apply_crl(crl))
            });
            match result {
                Ok(_) | Err(maos_domain::revocation::RevocationError::AlreadyApplied { .. }) => {}
                Err(error) => return Err(RegistryError::Transport(error.to_string())),
            }
        }
        if outcome == YankPolicyOutcome::QuarantineRequested {
            // The durable hold precedes the fence and the receipt; a failed write still fences.
            let held = match &self.gate {
                Some(gate) => gate.quarantine(
                    pid,
                    Hold {
                        spirit_id: name.to_owned(),
                        version: version.to_owned(),
                        origin: format!("{origin:?}"),
                        cause: cause.to_owned(),
                        publisher: Some(publisher),
                    },
                ),
                None => {
                    if let Some(pid) = pid {
                        self.capability.set_quarantined(pid, true);
                    }
                    Ok(())
                }
            };
            if let Some(pid) = pid {
                let receipt = serde_json::to_vec(&serde_json::json!({
                    "spirit_id": name, "spirit_pid": pid, "quarantined": true,
                }))
                .map_err(|e| RegistryError::Transport(e.to_string()))?;
                let _logged = self.tl.insert_frame_event(
                    FrameKind::CapabilityInvocation,
                    pid,
                    None,
                    "spirit.quarantined",
                    &receipt,
                    FrameOrigin::Kernel,
                );
            }
            held.map_err(|e| RegistryError::Transport(e.to_string()))?;
        }
        Ok(outcome)
    }
    fn installed(name: &str) -> Result<Option<(SignedPackage, std::path::PathBuf)>, RegistryError> {
        for (id, path) in
            maos_registry::storage::LocalFsRegistryStorage::default_installed_manifests()
                .map_err(|e| RegistryError::Transport(e.to_string()))?
        {
            if id != name {
                continue;
            }
            let directory = path
                .parent()
                .ok_or_else(|| RegistryError::Transport("install has no parent".into()))?;
            let bytes = std::fs::read(directory.join("signed_package.json"))
                .map_err(|e| RegistryError::Transport(e.to_string()))?;
            let pkg: SignedPackage =
                serde_json::from_slice(&bytes).map_err(|_| RegistryError::SignatureInvalid)?;
            if pkg.spirit_id.as_str() != name
                || !maos_registry::admission::verify_publisher_sig(&pkg)
            {
                return Err(RegistryError::SignatureInvalid);
            }
            return Ok(Some((pkg, directory.to_path_buf())));
        }
        Ok(None)
    }
    fn request_for_running(
        &self,
        spirit: &maos_kernel_core::scheduler::control_block::SpiritControlBlock,
        pkg: &SignedPackage,
        origin: YankOrigin,
        cause: &str,
        inputs: &maos_compliance::TerminalInputs,
        now: u64,
    ) -> Result<(), RegistryError> {
        let key = (
            spirit.spirit_id.clone(),
            pkg.version.clone(),
            cause.to_owned(),
        );
        {
            let mut observed = self
                .observed
                .lock()
                .map_err(|e| RegistryError::Transport(e.to_string()))?;
            match observed.get(&key) {
                Some(true) => return Ok(()),
                Some(false) => {}
                None => {
                    maos_compliance::observe_running_spirit(
                        pkg.spirit_id.as_str(),
                        &pkg.version,
                        None,
                        inputs,
                        now,
                        self,
                    );
                    observed.insert(key.clone(), false);
                }
            }
        }
        // Journal dedupe precedes effects; retry failed effects without holding
        // this mutex across the applier's asynchronous boundary.
        self.policy_request(pkg, origin, cause, Some(spirit.pid))?;
        self.observed
            .lock()
            .map_err(|e| RegistryError::Transport(e.to_string()))?
            .insert(key, true);
        Ok(())
    }

    pub fn reevaluate_at(&self, now: u64) -> Result<(), RegistryError> {
        let spirits: Vec<_> = self
            .scheduler
            .scbs()
            .read()
            .map_err(|e| RegistryError::Transport(e.to_string()))?
            .values()
            .cloned()
            .collect();
        let mut first_error = None;
        for spirit in spirits {
            let result = (|| {
                if spirit.current_state() == ScbLifecycleState::Unloaded {
                    return Ok(());
                }
                let Some((pkg, directory)) = Self::installed(&spirit.spirit_id)? else {
                    return Ok(());
                };
                if spirit
                    .runtime_snapshot()
                    .manifest
                    .class
                    .as_ref()
                    .is_none_or(|class| class.version != pkg.version)
                {
                    return Ok(());
                }
                let bytes = match std::fs::read(directory.join("vetting.json")) {
                    Ok(bytes) => bytes,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                    Err(e) => return Err(RegistryError::Transport(e.to_string())),
                };
                let promotion: maos_registry::install::InstalledVetting =
                    serde_json::from_slice(&bytes)
                        .map_err(|e| RegistryError::Transport(e.to_string()))?;
                let seed = maos_domain::audit_key::load_audit_key_seed(&None)
                    .map_err(|e| RegistryError::Transport(e.to_string()))?;
                let root = maos_domain::audit_key::derive_audit_public_key(&seed);
                use maos_compliance::vetting::VettingRejection;
                let (cause, inputs) = match promotion.verify(&pkg, &root, now) {
                    Ok(_) => return Ok(()),
                    Err(VettingRejection::Expired { .. }) => (
                        "expiry-lapse",
                        maos_compliance::TerminalInputs {
                            attestation_expired: true,
                            ..Default::default()
                        },
                    ),
                    Err(
                        VettingRejection::VetterKeyRevoked { .. }
                        | VettingRejection::AttestationRevoked,
                    ) => (
                        "vetting-revocation",
                        maos_compliance::TerminalInputs {
                            vetting_revoked: true,
                            ..Default::default()
                        },
                    ),
                    Err(error) => return Err(RegistryError::Transport(error.to_string())),
                };
                self.request_for_running(&spirit, &pkg, YankOrigin::Vetter, cause, &inputs, now)
            })();
            if let Err(error) = result {
                self.record(
                    "vetting-reevaluation-rejected",
                    &serde_json::json!({"spirit_id":spirit.spirit_id, "reason":error.to_string()}),
                )?;
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}
impl maos_compliance::TerminalObservationSink for YankRuntime {
    fn journal_terminal_observation(
        &self,
        observation: &maos_compliance::RunningSpiritObservation,
    ) {
        if let Err(error) = self.record("vetting-terminal-observation", observation) {
            panic!("terminal observation serialization failed before delivery: {error}");
        }
    }
}
impl YankObserver for YankRuntime {
    fn on_yank(&self, entry: &YankEntry) -> Result<YankDisposition, RegistryError> {
        let installed = match Self::installed(entry.spirit_id.as_str()) {
            Ok(installed) => installed,
            Err(RegistryError::SignatureInvalid) => {
                return Ok(YankDisposition::Rejected(
                    "installed signed subject is invalid".into(),
                ))
            }
            Err(error) => return Err(error),
        };
        let publisher = match installed.as_ref() {
            Some((pkg, _)) => pkg.publisher_pubkey,
            None => {
                match maos_registry::storage::LocalFsRegistryStorage::default_installed_publisher(
                    entry.spirit_id.as_str(),
                )
                .map_err(|e| RegistryError::Transport(e.to_string()))?
                {
                    Some(publisher) => publisher,
                    None => {
                        return Ok(YankDisposition::Rejected(
                            "no pinned publisher for uninstalled subject".into(),
                        ))
                    }
                }
            }
        };
        // Publisher withdrawals do not depend on the availability of vetter metadata.
        let keyring = if entry.origin != Some(YankOrigin::Vetter) {
            None
        } else if let Some((_, directory)) = &installed {
            match std::fs::read(directory.join("vetting.json")) {
                Ok(bytes) => {
                    let promotion: maos_registry::install::InstalledVetting =
                        match serde_json::from_slice(&bytes) {
                            Ok(promotion) => promotion,
                            Err(error) => {
                                return Ok(YankDisposition::Rejected(format!(
                                    "invalid promotion metadata: {error}"
                                )))
                            }
                        };
                    let bytes = std::fs::read(promotion.keyring_path)
                        .map_err(|e| RegistryError::Transport(e.to_string()))?;
                    match serde_cbor::from_slice::<maos_compliance::VetterKeyring>(&bytes) {
                        Ok(keyring) => Some(keyring),
                        Err(error) => {
                            return Ok(YankDisposition::Rejected(format!(
                                "invalid vetter keyring: {error}"
                            )))
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(RegistryError::Transport(e.to_string())),
            }
        } else {
            None
        };
        let root = if keyring.is_some() {
            let seed = maos_domain::audit_key::load_audit_key_seed(&None)
                .map_err(|e| RegistryError::Transport(e.to_string()))?;
            Some(maos_domain::audit_key::derive_audit_public_key(&seed))
        } else {
            None
        };
        let now = (self.clock)().map_err(RegistryError::Transport)?;
        if let Err(reason) = maos_registry::yank_auth::verify_entry(
            entry,
            &publisher,
            keyring.as_ref().zip(root.as_ref()),
            &self.registry_uri,
            now,
        ) {
            return Ok(YankDisposition::Rejected(reason));
        }
        let id = maos_registry::yank::authorization_id(entry).map_err(|reason| {
            RegistryError::Transport(format!("verified yank without an identity: {reason}"))
        })?;
        if self.already_applied(&id, entry)? {
            self.record("yank-replay", entry)?;
            return Ok(YankDisposition::Verified);
        }
        let Some((pkg, directory)) = installed else {
            self.record("yank-verified-not-actionable", entry)?;
            return Ok(YankDisposition::Verified);
        };
        let origin: maos_registry::origin::RegistryOrigin = serde_json::from_slice(
            &std::fs::read(directory.join("origin.json"))
                .map_err(|e| RegistryError::Transport(e.to_string()))?,
        )
        .map_err(|e| RegistryError::Transport(e.to_string()))?;
        if pkg.version != entry.version
            || !matches!(origin,
            maos_registry::origin::RegistryOrigin::Remote { ref uri } if uri == &self.registry_uri)
        {
            self.record("yank-verified-not-actionable", entry)?;
            return Ok(YankDisposition::Verified);
        }
        self.record("yank-poller:remote-yank-propagated", entry)?;
        let origin = entry.origin.ok_or(RegistryError::SignatureInvalid)?;
        let spirits: Vec<_> = self
            .scheduler
            .scbs()
            .read()
            .map_err(|e| RegistryError::Transport(e.to_string()))?
            .values()
            .filter(|spirit| {
                spirit.spirit_id == entry.spirit_id.as_str()
                    && spirit.current_state() != ScbLifecycleState::Unloaded
                    && spirit
                        .runtime_snapshot()
                        .manifest
                        .class
                        .as_ref()
                        .is_some_and(|class| class.version == entry.version)
            })
            .cloned()
            .collect();
        if spirits.is_empty() {
            self.policy_request(&pkg, origin, &entry.reason, None)?;
        } else {
            for spirit in spirits {
                self.request_for_running(
                    &spirit,
                    &pkg,
                    origin,
                    "registry-yank",
                    &maos_compliance::TerminalInputs {
                        registry_yanked: true,
                        ..Default::default()
                    },
                    now,
                )?;
            }
        }
        // The effect is idempotent and already done: a failed record only costs replay protection
        // for this entry, and must not stop the yanks behind it.
        if let Err(error) = self.mark_applied(id) {
            eprintln!("yank applied set not recorded: {error}");
        }
        Ok(YankDisposition::Verified)
    }
    fn on_rejected(&self, entry: &YankEntry, reason: &str) -> Result<(), RegistryError> {
        // A parked row is redelivered every poll: journal each (sequence, reason) once.
        let hash = std::hash::BuildHasher::hash_one(
            &std::hash::BuildHasherDefault::<std::collections::hash_map::DefaultHasher>::default(),
            reason,
        );
        {
            let mut seen = self
                .rejected
                .lock()
                .map_err(|e| RegistryError::Transport(e.to_string()))?;
            if seen.get(&entry.sequence) == Some(&hash) {
                return Ok(());
            }
            if seen.len() >= 8192 {
                seen.clear();
            }
            seen.insert(entry.sequence, hash);
        }
        let label = if reason.starts_with("yank-sequence-anomaly") {
            "yank-sequence-anomaly"
        } else {
            "yank-rejected"
        };
        self.record(
            label,
            &serde_json::json!({"sequence":entry.sequence,
            "spirit_id":entry.spirit_id, "version":entry.version, "reason":reason}),
        )
    }
    fn on_poll(&self) -> Result<(), RegistryError> {
        self.reevaluate_at((self.clock)().map_err(RegistryError::Transport)?)
    }
}

/// Own the poller's kernel references through graceful and early-return teardown.
#[derive(Default)]
pub struct PollTask {
    task: Option<(
        tokio::sync::watch::Sender<bool>,
        tokio::task::JoinHandle<()>,
    )>,
}
impl PollTask {
    pub fn start(
        poller: Arc<maos_registry::yank::YankPoller>,
        interval: std::time::Duration,
    ) -> Self {
        let (stop, stopped) = tokio::sync::watch::channel(false);
        let task = tokio::spawn(maos_registry::yank::yank_poller_production_loop(
            poller, stopped, interval,
        ));
        Self {
            task: Some((stop, task)),
        }
    }
    /// No registry means no remote poller. This independent local timer still
    /// discovers later promotions, without blocking boot's first tick.
    pub fn start_local(observer: Arc<dyn YankObserver>, interval: std::time::Duration) -> Self {
        let (stop, mut stopped) = tokio::sync::watch::channel(false);
        let task = tokio::spawn(async move {
            loop {
                if *stopped.borrow() {
                    break;
                }
                tokio::select! {
                    _ = tokio::time::sleep(interval) => {
                        if let Err(error) = observer.on_poll() { eprintln!("local vetting re-evaluation failed: {error}"); }
                    },
                    _ = stopped.changed() => break,
                }
            }
        });
        Self {
            task: Some((stop, task)),
        }
    }
    pub async fn shutdown(&mut self) {
        let Some((stop, task)) = self.task.take() else {
            return;
        };
        let _ = stop.send(true);
        if let Err(error) = task.await {
            eprintln!("yank poller shutdown failed: {error}");
        }
    }
}
impl Drop for PollTask {
    fn drop(&mut self) {
        if let Some((stop, task)) = &self.task {
            let _ = stop.send(true);
            task.abort();
        }
    }
}

pub fn local_yank_crl(
    name: &str,
    version: &str,
    reason: &str,
) -> Result<maos_domain::revocation::SignedRevocationList, String> {
    use maos_domain::revocation::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    let seed = maos_domain::audit_key::load_audit_key_seed(&None).map_err(|e| e.to_string())?;
    let key = Ed25519KeyPair::from_seed_unchecked(&seed).map_err(|e| e.to_string())?;
    let entries = vec![RevocationEntry::new(
        name,
        format!("={version}"),
        format!("registry-yank: {reason}"),
        None,
    )
    .map_err(|e| e.to_string())?];
    let signature = key
        .sign(&canonical_entries_bytes(&entries).map_err(|e| e.to_string())?)
        .as_ref()
        .try_into()
        .map_err(|_| "invalid signature length")?;
    SignedRevocationList::new(
        CrlId::from_entries(&entries).map_err(|e| e.to_string())?,
        1,
        maos_registry::yank_auth::now_unix_ms()?.saturating_mul(1_000_000),
        RevocationOrigin::RegistryYank,
        entries,
        signature,
        key.public_key()
            .as_ref()
            .try_into()
            .map_err(|_| "invalid public key length")?,
    )
    .map_err(|e| e.to_string())
}
