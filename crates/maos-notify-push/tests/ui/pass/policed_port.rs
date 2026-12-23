// Positive control: the same call compiles once the adapter stands behind a policy. If this stops compiling,
// the three failures next to it no longer prove what they claim.
use maos_domain::outbound::fixture;
use maos_notify_push::{MobilePushHttp, PushConfig};
use maos_secrets::timed_http::TimedHttp;

fn main() {
    let _ = MobilePushHttp::new(
        PushConfig::new("https://push.example/hook", None),
        fixture::policed(TimedHttp::default()),
    );
}
