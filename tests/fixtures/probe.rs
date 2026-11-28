use std::{
    env,
    io::{self, Write},
    thread,
    time::Duration,
};

fn main() {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some("argv") => {
            println!("{}", env::current_dir().unwrap().display());
            for arg in args {
                println!("[{arg}]");
            }
        }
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
        Some("wait") => {
            println!("child-ready");
            thread::sleep(Duration::from_secs(30));
        }
        Some("exit") => std::process::exit(args.next().unwrap().parse().unwrap()),
        _ => panic!("unknown probe command"),
    }
}
