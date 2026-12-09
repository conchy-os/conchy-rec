use anyhow::Result;
use clap::Parser;

use conchy_rec::{cli::Cli, recorder::execute};

fn main() -> Result<()> {
    let cli = Cli::parse();
    let exit_code = execute(&cli)?;
    if exit_code != 0 {
        std::process::exit(exit_code);
    }
    Ok(())
}
