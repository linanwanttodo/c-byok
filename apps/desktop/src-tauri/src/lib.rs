mod desktop;
#[cfg(not(dev))]
mod frontend;
mod resource_limits;
mod startup;
mod tray;
mod update;

// mimalloc 在释放时主动向操作系统归还内存,避免 glibc 保留页导致
// 关闭窗口后 RSS 无法回落到静默启动水平。
#[global_allocator]
static GLOBAL_ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

pub fn run() -> std::process::ExitCode {
    // 部分 Linux 驱动上 WebKitGTK 的 DMABUF 渲染会白屏或崩溃。
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
    if let Some(exit_code) = update::run_replacement_if_requested() {
        return exit_code;
    }
    if let Some(exit_code) = update::run_cli_toggle_if_requested() {
        return exit_code;
    }
    desktop::run()
}
