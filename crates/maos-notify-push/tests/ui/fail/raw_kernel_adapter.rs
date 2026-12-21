// A raw kernel adapter is not a `PolicedPort`: only `PolicedPort::new(PolicedIo::new(..))` and
// `outbound_io::for_class` make one.
use maos_kernel_core::api::IoSubsystemAdapter;
use maos_notify_push::{MobilePushHttp, PushConfig};

fn main() {
    let _ = MobilePushHttp::new(
        PushConfig::new("https://push.example/hook", None),
        IoSubsystemAdapter::new(),
    );
}
