use std::time::Instant;
fn main() {
    let src = std::env::args().nth(1).unwrap();
    let dir = std::path::PathBuf::from(std::env::args().nth(2).unwrap());
    let copy = dir.join("c.md");
    std::fs::copy(&src, &copy).unwrap();
    let mut text = std::fs::read_to_string(&copy).unwrap();
    let t = Instant::now();
    let (s, _) = lectern_core::mmap::load(&copy).unwrap();
    println!("load(clone+map) {:.2} ms mapped={}", t.elapsed().as_secs_f64()*1e3, s.is_mapped());
    let t = Instant::now();
    let h = xxhash_rust::xxh3::xxh3_64(&s);
    println!("hash all via clone (cold) {:.2} ms {h:x}", t.elapsed().as_secs_f64()*1e3);
    let t = Instant::now();
    let h = xxhash_rust::xxh3::xxh3_64(&s);
    println!("hash all via clone (warm) {:.2} ms {h:x}", t.elapsed().as_secs_f64()*1e3);
    text.push_str("\nappended\n");
    std::fs::write(&copy, &text).unwrap();
    let t = Instant::now();
    let b = std::fs::read(&copy).unwrap();
    println!("read original (page cache) {:.2} ms {}", t.elapsed().as_secs_f64()*1e3, b.len());
    let f = std::fs::File::open(&copy).unwrap();
    let m = unsafe { memmap2::Mmap::map(&f).unwrap() };
    let t = Instant::now();
    let h = xxhash_rust::xxh3::xxh3_64(&m);
    println!("hash all via direct map of original {:.2} ms {h:x}", t.elapsed().as_secs_f64()*1e3);
}
