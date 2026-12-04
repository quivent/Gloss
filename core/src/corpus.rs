//! Deterministic Markdown corpus for tests and benchmarks: prose, headings,
//! nested lists, task lists, tables, fences, quotes, references and images,
//! in proportions typical of specs and agent reports.

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1)
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545F4914F6CDD1D)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next_u64() % n }
    }
    pub fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[self.below(v.len() as u64) as usize]
    }
}

const WORDS: &[&str] = &[
    "index", "block", "window", "reader", "anchor", "change", "agent", "spec", "report", "memory",
    "latency", "scroll", "outline", "section", "task", "progress", "render", "budget", "measure",
    "the", "a", "of", "to", "and", "in", "is", "for", "with", "on", "that", "by", "this", "it",
    "from", "each", "only", "never", "when", "where", "keeps", "draws", "reads", "writes",
];

fn sentence(r: &mut Rng) -> String {
    let n = 6 + r.below(14);
    let mut s = String::new();
    for i in 0..n {
        let w = *r.pick(WORDS);
        if i == 0 {
            let mut c = w.chars();
            s.push_str(&c.next().unwrap().to_uppercase().collect::<String>());
            s.push_str(c.as_str());
        } else {
            s.push(' ');
            match r.below(30) {
                0 => s.push_str(&format!("*{w}*")),
                1 => s.push_str(&format!("**{w}**")),
                2 => s.push_str(&format!("`{w}`")),
                3 => s.push_str(&format!("[{w}](./{w}.md)")),
                4 => s.push_str(&format!("[{w}][ref{}]", r.below(8))),
                _ => s.push_str(w),
            }
        }
    }
    s.push('.');
    s
}

fn paragraph(r: &mut Rng) -> String {
    let n = 1 + r.below(5);
    (0..n).map(|_| sentence(r)).collect::<Vec<_>>().join(if r.below(3) == 0 { "\n" } else { " " })
}

/// One block of Markdown (no trailing blank line).
pub fn block(r: &mut Rng, h: &mut u32) -> String {
    match r.below(100) {
        0..=7 => {
            *h += 1;
            let level = 1 + r.below(3) as usize;
            format!("{} Section {} {}", "#".repeat(level), h, r.pick(WORDS))
        }
        8..=45 => paragraph(r),
        46..=57 => {
            let n = 2 + r.below(6);
            (0..n)
                .map(|i| {
                    let nest = if i > 0 && r.below(4) == 0 { "  " } else { "" };
                    format!("{nest}- {}", sentence(r))
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
        58..=67 => {
            let n = 2 + r.below(8);
            (0..n)
                .map(|_| format!("- [{}] {}", if r.below(3) == 0 { "x" } else { " " }, sentence(r)))
                .collect::<Vec<_>>()
                .join("\n")
        }
        68..=73 => {
            let n = 2 + r.below(4);
            (0..n).map(|i| format!("{}. {}", i + 1, sentence(r))).collect::<Vec<_>>().join("\n")
        }
        74..=80 => {
            let n = 2 + r.below(15);
            let body: Vec<String> = (0..n).map(|i| format!("    let v{i} = index.window({i}); // {}", r.pick(WORDS))).collect();
            format!("```rust\nfn f() {{\n{}\n}}\n```", body.join("\n"))
        }
        81..=85 => {
            let rows = 2 + r.below(10);
            let mut t = String::from("| name | value | note |\n|---|---:|:---|\n");
            for i in 0..rows {
                t.push_str(&format!("| {} | {} | {} |\n", r.pick(WORDS), i * 7, r.pick(WORDS)));
            }
            t.pop();
            t
        }
        86..=89 => format!("> {}\n> {}", sentence(r), sentence(r)),
        90..=91 => "---".to_string(),
        92..=93 => format!("![chart {}](img/chart{}.png)", r.below(9), r.below(9)),
        94..=95 => format!("[ref{}]: ./docs/ref{}.md \"Reference\"", r.below(8), r.below(8)),
        _ => paragraph(r),
    }
}

/// A document of about `bytes` bytes, the same for the same seed.
pub fn document(seed: u64, bytes: usize) -> String {
    let mut r = Rng::new(seed);
    let mut h = 0u32;
    let mut s = String::with_capacity(bytes + 4096);
    s.push_str("---\ntitle: Generated corpus\nstatus: in-progress\nowner: bench\n---\n\n");
    while s.len() < bytes {
        s.push_str(&block(&mut r, &mut h));
        s.push_str("\n\n");
    }
    s
}
