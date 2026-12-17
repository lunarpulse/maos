//! The admitted-model gate (S1, operator ruling Q6): a driver serves any
//! admitted model of its provider — the configured default plus every model the
//! composition root admitted for it — and refuses any other requested model
//! before a transport call.

use maos_domain::ports::inference::{InferenceRequest, InferenceResponse};

use crate::provider::{Provider, ProviderError, RecordedCompletion};

/// Wraps a driver so a request naming `options.model_id` outside `admitted` is
/// refused without touching the wire. A request naming no model is the
/// driver's configured default.
pub struct AdmittedModels<P> {
    inner: P,
    admitted: Vec<String>,
}

impl<P: Provider> AdmittedModels<P> {
    pub fn new(inner: P, admitted: Vec<String>) -> Self {
        Self { inner, admitted }
    }

    fn admit(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
        if let Some(model) = req.options.model_id.as_deref() {
            if !self.admitted.iter().any(|admitted| admitted == model) {
                return Err(ProviderError::ModelPinRefused);
            }
        }
        Ok(())
    }
}

impl<P: Provider> Provider for AdmittedModels<P> {
    fn complete(&self, req: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
        self.admit(req)?;
        self.inner.complete(req)
    }

    fn check_intent(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
        self.admit(req)?;
        self.inner.check_intent(req)
    }

    fn check_recording(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
        self.admit(req)?;
        self.inner.check_recording(req)
    }

    fn complete_recorded(
        &self,
        req: &InferenceRequest,
    ) -> Result<RecordedCompletion, ProviderError> {
        self.admit(req)?;
        self.inner.complete_recorded(req)
    }

    fn credential_fingerprint(&self) -> u64 {
        self.inner.credential_fingerprint()
    }
}
