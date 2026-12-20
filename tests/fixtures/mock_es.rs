use std::{env, path::Path, process};

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    if args == ["-get-everything-version"] {
        println!("1.4.1.1026");
        return;
    }
    if args.first().is_none_or(|arg| arg != "-path")
        || !args.windows(2).any(|pair| pair == ["-cp", "65001"])
        || !args.iter().any(|arg| arg == "-full-path-and-name")
        || args.iter().any(|arg| matches!(arg.as_str(), "-no-regex" | "-no-footer" | "-full-path"))
    {
        process::exit(6);
    }
    if args.iter().any(|arg| arg == "nopath:unavailable") {
        process::exit(8);
    }
    let root = Path::new(&args[1]);
    println!("{}\t7", root.join("owned résumé.txt").display());
}
