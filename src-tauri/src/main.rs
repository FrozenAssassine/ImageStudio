#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|a| a == "--aitest").unwrap_or(false) {
        image_studio_lib::aitest(&args[2], args.get(3).map(|s| s.as_str()).unwrap_or("mlsd"));
        return;
    }
    if args.get(1).map(|a| a == "--models").unwrap_or(false) {
        image_studio_lib::describe_models();
        return;
    }
    if args.get(1).map(|a| a == "--selftest").unwrap_or(false) {
        image_studio_lib::selftest(&args[2..]);
        return;
    }
    image_studio_lib::run()
}
