//! A plain benchmark: a synthetic power-law graph, then build and solve timings.
//!
//! cargo run --release -p eigentrust --example bench -- [nodes] [edges] [seeds]
//!
//! Defaults: 1,000,000 nodes, 20,000,000 edges, 8 seeds. Out-degrees and in-degrees are both
//! skewed (a few accounts write and receive most of the edges), weights 1..=5. Runs the build
//! and the solves once per thread count (1 and all cores).

use eigentrust::{Edge, Options, Transposed, solve, solve_multi};
use std::time::Instant;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn main() {
    let args: Vec<usize> = std::env::args().skip(1).map(|a| a.replace('_', "").parse().expect("a number")).collect();
    let n = *args.first().unwrap_or(&1_000_000);
    let m = *args.get(1).unwrap_or(&20_000_000);
    let k = *args.get(2).unwrap_or(&8);

    let t0 = Instant::now();
    let mut rng = Rng(42);
    // Zipf-like by inverse power: u^3 puts most mass on low ids; sources less skewed than targets.
    let edges: Vec<Edge> = (0..m)
        .map(|_| {
            let src = (n as f64 * rng.unit().powf(2.0)) as u32;
            let dst = (n as f64 * rng.unit().powf(3.0)) as u32;
            Edge::new(src, dst, 1.0 + (rng.next() % 5) as f64)
        })
        .collect();
    println!("graph: {n} nodes, {m} raw edges, generated in {:.2}s", t0.elapsed().as_secs_f64());

    let cores = std::thread::available_parallelism().map(|x| x.get()).unwrap_or(1);
    let mut counts = vec![1];
    if cores > 1 {
        counts.push(cores);
    }
    for threads in counts {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
        pool.install(|| {
            let t = Instant::now();
            let mat = Transposed::from_edges(n, edges.clone()).unwrap();
            let build = t.elapsed().as_secs_f64();

            let mut p = vec![0.0; n];
            for s in 0..k {
                p[s * 997] = 1.0;
            }
            let opts = Options::default();
            let t = Instant::now();
            let one = solve(&mat, &p, &opts, None).unwrap();
            let single = t.elapsed().as_secs_f64();

            let t = Instant::now();
            let warm = solve(&mat, &p, &opts, Some(&one.t)).unwrap();
            let warm_s = t.elapsed().as_secs_f64();

            let mut ps = vec![0.0; n * k];
            for s in 0..k {
                ps[s * 997 * k + s] = 1.0;
            }
            let t = Instant::now();
            let multi = solve_multi(&mat, &ps, k, &opts, None).unwrap();
            let multi_s = t.elapsed().as_secs_f64();

            println!(
                "threads {threads}: build {build:.2}s ({} entries after merging, {} dangling); \
                 solve {single:.2}s, {} iterations, {:.1} ms/iteration, residual {:.1e}; \
                 warm restart {warm_s:.3}s, {} iterations; \
                 {k} seeds at once {multi_s:.2}s, {} iterations, {:.1} ms/iteration",
                mat.nnz(),
                mat.dangling.len(),
                one.iterations,
                1000.0 * single / one.iterations as f64,
                one.residual,
                warm.iterations,
                multi.iterations,
                1000.0 * multi_s / multi.iterations as f64,
            );
        });
    }
}
