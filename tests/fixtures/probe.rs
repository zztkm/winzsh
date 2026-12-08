use std::{
    env, fs,
    io::{self, Write},
    os::windows::fs::OpenOptionsExt,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

// Hold an exclusive file (and the inherited stdout handle) so tests can
// observe process cleanup without relying on PID reuse or killing by name.
fn hold() {
    let _held = fs::File::options()
        .create_new(true)
        .write(true)
        .share_mode(0)
        .open("held")
        .unwrap();
    thread::sleep(Duration::from_secs(6));
}

fn prompt() {
    match env::var("WINZSH_TEST_PROMPT").unwrap().as_str() {
        "ok" => print!("{}> \r\n", env::var("LABEL").unwrap()),
        "stall" => hold(),
        "failed" => {
            println!("do not display");
            std::process::exit(3);
        }
        mode @ ("descendant" | "closed-output") => {
            let mut command = Command::new(env::current_exe().unwrap());
            if mode == "closed-output" {
                // Redirecting STDOUT alone still lets CreateProcess inherit a
                // spare copy of the original handle. Model a child with *no*
                // reference to the capture pipe, not merely a different stdout.
                use std::os::windows::io::{AsRawHandle, RawHandle};
                #[link(name = "kernel32")]
                unsafe extern "system" {
                    fn SetHandleInformation(handle: RawHandle, mask: u32, flags: u32) -> i32;
                }
                assert_ne!(
                    unsafe { SetHandleInformation(io::stdout().as_raw_handle(), 1, 0) },
                    0
                );
                command.stdout(Stdio::null());
            }
            let mut child = command.arg("hold").spawn().unwrap();
            while !std::path::Path::new("held").exists() {
                assert!(child.try_wait().unwrap().is_none());
                thread::sleep(Duration::from_millis(5));
            }
            print!("root output");
        }
        size => io::stdout()
            .write_all(&vec![b'x'; size.parse().unwrap()])
            .unwrap(),
    }
}

fn main() {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        None => prompt(),
        Some("--version") => println!("winzsh 2000.1.0-dev"),
        Some("hold") => hold(),
        Some("argv") => {
            println!("{}", env::current_dir().unwrap().display());
            for arg in args {
                println!("[{arg}]");
            }
        }
        Some("has-env") => println!("{}", env::var_os(args.next().unwrap()).is_some()),
        Some("env") => println!("{}", env::var(args.next().unwrap()).unwrap_or_default()),
        Some("copy") => {
            io::copy(&mut io::stdin().lock(), &mut io::stdout().lock()).unwrap();
        }
        Some("emit") => {
            let bytes: Vec<u8> = (0..=255).collect();
            let mut output = io::stdout().lock();
            for _ in 0..1024 {
                output.write_all(&bytes).unwrap();
            }
        }
        Some("await-file") => {
            let path = args.next().unwrap();
            let value = args.next().unwrap();
            let deadline = Instant::now() + Duration::from_secs(3);
            while !std::path::Path::new(&path).is_file() {
                assert!(
                    Instant::now() < deadline,
                    "downstream did not create {}",
                    path
                );
                thread::sleep(Duration::from_millis(5));
            }
            println!("{value}");
        }
        Some("wait") => {
            println!("child-ready");
            thread::sleep(Duration::from_secs(30));
        }
        Some("exit") => std::process::exit(args.next().unwrap().parse().unwrap()),
        _ => panic!("unknown probe command"),
    }
}
