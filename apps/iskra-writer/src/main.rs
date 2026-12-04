mod corpus;
mod doc;
mod io;
mod layout;
mod render;
mod spell;
mod ui;
#[cfg(test)]
mod tests;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("check") if args.len() == 2 => corpus::run(std::path::Path::new(&args[1])),
        Some("convert") if args.len() == 3 => {
            let mut fs = cosmic_text::FontSystem::new();
            let t0 = std::time::Instant::now();
            let d = io::open(std::path::Path::new(&args[1])).unwrap();
            eprintln!("read in {:?}", t0.elapsed());
            let mut eng = layout::Engine::new();
            let t = std::time::Instant::now();
            let l = eng.document(&mut fs, &d);
            eprintln!("{} pages in {:?}", l.pages.len(), t.elapsed());
            if std::env::var_os("ISKRA_PROFILE").is_some() {
                // Relayout with every paragraph cached, as after an edit.
                let t = std::time::Instant::now();
                let l2 = eng.document(&mut fs, &d);
                eprintln!("again: {} pages in {:?}", l2.pages.len(), t.elapsed());
            }
            let out = &args[2];
            if out.ends_with(".pdf") {
                std::fs::write(out, render::pdf::export(&mut fs, &d, &l).unwrap()).unwrap();
            } else if [".docx", ".odt", ".rtf", ".md", ".txt"].iter().any(|e| out.ends_with(e)) {
                io::save(&d, std::path::Path::new(out)).unwrap();
            } else {
                let mut r = render::raster::Raster::default();
                for (i, p) in l.pages.iter().enumerate() {
                    r.page(&mut fs, &d.media, p, 1.0).unwrap().save_png(format!("{out}-{}.png", i + 1)).unwrap();
                }
            }
            if let Ok(st) = std::fs::read_to_string("/proc/self/status") {
                st.lines().filter(|l| l.starts_with("VmHWM")).for_each(|l| eprintln!("{l}"));
            }
            eprintln!("total {:?}", t0.elapsed());
        }
        Some("-h" | "--help") => eprintln!("usage: iskra-writer [FILE]\n       iskra-writer convert IN OUT   (.docx/.odt/.rtf/.md/.txt to .pdf/.docx/.odt/.rtf/.md/.txt, or PNG pages)"),
        _ => {
            if let Err(e) = ui::run(args.first().map(std::path::PathBuf::from)) {
                eprintln!("iskra-writer: {e}");
                std::process::exit(1);
            }
        }
    }
}
