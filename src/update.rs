use std::{
    env, io,
    process::{Command, Stdio},
};

// Only trusted, embedded code goes on the PowerShell command line. In
// particular an installation path can contain spaces, quotes or metacharacters.
const SCRIPT: &str = concat!(
    "$encoding = [Console]::OutputEncoding; try { & {\n",
    include_str!("self-update.ps1"),
    "\n} $env:WINZSH_UPDATE_EXE $env:WINZSH_UPDATE_VERSION ($env:WINZSH_UPDATE_CHECK -eq '1')",
    "\n} catch { [Console]::Error.WriteLine(('winzsh: self update: {0}' -f $_.Exception.Message)); exit 1 }",
    " finally { [Console]::OutputEncoding = $encoding }",
);

pub fn run(check: bool) -> io::Result<i32> {
    let home = crate::system::directory()?.join(r"WindowsPowerShell\v1.0");
    let status = Command::new(home.join("powershell.exe"))
        .current_dir(&home)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            SCRIPT,
        ])
        .env("PSModulePath", home.join("Modules"))
        .env("WINZSH_UPDATE_EXE", env::current_exe()?)
        .env("WINZSH_UPDATE_VERSION", env!("CARGO_PKG_VERSION"))
        .env("WINZSH_UPDATE_CHECK", if check { "1" } else { "0" })
        .stdin(Stdio::null())
        .status()?;
    Ok(status.code().unwrap_or(1))
}
