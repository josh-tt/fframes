pub fn build<T: clap::Subcommand>() -> clap::Command {
    // Clap's generated debug builder needs the stack reserved for the Windows
    // player in examples/signal-lab/build.rs. Libtest uses smaller workers.
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| T::augment_subcommands(clap::Command::new("session")))
        .unwrap()
        .join()
        .unwrap()
}
