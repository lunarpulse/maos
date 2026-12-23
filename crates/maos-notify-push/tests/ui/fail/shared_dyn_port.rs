// An erased `Arc<dyn IoSubsystemPort>` does not say that a policy stands in front of it.
use maos_domain::ports::io_subsystem::IoSubsystemPort;
use maos_notify_push::{MobilePushHttp, PushConfig};
use maos_secrets::timed_http::TimedHttp;
use std::sync::Arc;

fn main() {
    let io: Arc<dyn IoSubsystemPort> = Arc::new(TimedHttp::default());
    let _ = MobilePushHttp::new(PushConfig::new("https://push.example/hook", None), io);
}
