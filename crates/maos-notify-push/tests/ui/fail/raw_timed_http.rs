// The timed inner adapter is not a `PolicedPort` either.
use maos_notify_push::{MobilePushHttp, PushConfig};
use maos_secrets::timed_http::TimedHttp;

fn main() {
    let _ = MobilePushHttp::new(
        PushConfig::new("https://push.example/hook", None),
        TimedHttp::default(),
    );
}
