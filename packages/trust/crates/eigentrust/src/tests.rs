use super::*;

/// splitmix64: a fixed-seed PRNG so the tests need no dependency.
pub(crate) struct Rng(u64);
impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        Rng(seed)
    }
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub(crate) fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    pub(crate) fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn random_edges(rng: &mut Rng, n: usize, m: usize) -> Vec<Edge> {
    (0..m).map(|_| Edge::new(rng.below(n as u64) as u32, rng.below(n as u64) as u32, 0.1 + 3.0 * rng.unit())).collect()
}

fn seeds_p(n: usize, seeds: &[usize]) -> Vec<f64> {
    let mut p = vec![0.0; n];
    for &s in seeds {
        p[s] = 1.0;
    }
    p
}

/// Dense reference: the same iteration with plain loops, from the same edges.
fn dense_reference(n: usize, edges: &[Edge], p: &[f64], a: f64) -> Vec<f64> {
    let mut c = vec![vec![0.0f64; n]; n];
    for e in edges {
        if e.src != e.dst && e.w > 0.0 {
            c[e.src as usize][e.dst as usize] += e.w;
        }
    }
    let mut dangling = vec![false; n];
    for i in 0..n {
        let s: f64 = c[i].iter().sum();
        if s == 0.0 {
            dangling[i] = true;
        } else {
            for x in c[i].iter_mut() {
                *x /= s;
            }
        }
    }
    let ps: f64 = p.iter().sum();
    let p: Vec<f64> = p.iter().map(|x| x / ps).collect();
    let mut t = p.clone();
    for _ in 0..10_000 {
        let d: f64 = (0..n).filter(|&i| dangling[i]).map(|i| t[i]).sum();
        let mut next = vec![0.0; n];
        for j in 0..n {
            let ct: f64 = (0..n).map(|i| c[i][j] * t[i]).sum();
            next[j] = (1.0 - a) * (ct + d * p[j]) + a * p[j];
        }
        let s: f64 = next.iter().sum();
        let diff: f64 = next.iter().zip(&t).map(|(x, y)| (x / s - y).abs()).sum();
        t = next.iter().map(|x| x / s).collect();
        if diff < 1e-14 {
            break;
        }
    }
    t
}

fn close(a: &[f64], b: &[f64], tol: f64) {
    assert_eq!(a.len(), b.len());
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        assert!((x - y).abs() <= tol, "entry {i}: {x} vs {y} (tol {tol})");
    }
}

fn opts() -> Options {
    Options { restart: 0.15, tolerance: 1e-12, max_iterations: 1000 }
}

#[test]
fn matches_dense_reference_on_random_graphs() {
    let mut rng = Rng::new(7);
    for case in 0..20 {
        let n = 2 + rng.below(40) as usize;
        let m = rng.below(4 * n as u64) as usize;
        let edges = random_edges(&mut rng, n, m);
        let seeds: Vec<usize> = (0..1 + rng.below(3) as usize).map(|_| rng.below(n as u64) as usize).collect();
        let p = seeds_p(n, &seeds);
        let mat = Transposed::from_edges(n, edges.clone()).unwrap();
        let got = solve(&mat, &p, &opts(), None).unwrap();
        assert!(got.converged, "case {case}");
        let want = dense_reference(n, &edges, &p, 0.15);
        // c_ij is stored as f32, so agreement is to about 1e-6.
        close(&got.t, &want, 2e-6);
    }
}

#[test]
fn three_node_cycle_by_hand() {
    // 0 -> 1 -> 2 -> 0, seed 0: t0 = 0.85 t2 + 0.15, t1 = 0.85 t0, t2 = 0.85 t1.
    let mat = Transposed::from_edges(3, vec![Edge::new(0, 1, 1.0), Edge::new(1, 2, 5.0), Edge::new(2, 0, 2.0)]).unwrap();
    let t0 = 0.15 / (1.0 - 0.85f64.powi(3));
    let want = [t0, 0.85 * t0, 0.85 * 0.85 * t0];
    let got = solve(&mat, &[1.0, 0.0, 0.0], &opts(), None).unwrap();
    close(&got.t, &want, 1e-12);
    assert!(mat.dangling.is_empty());
}

#[test]
fn four_node_with_dangling_by_hand() {
    // 0 -> 1 (1), 0 -> 2 (3), 1 -> 3, 2 -> 3; 3 is dangling and gives back to the seed 0.
    // y = a (I - (1-a) Cᵀ)⁻¹ e0: y0 = .15, y1 = .85·.25·.15, y2 = .85·.75·.15, y3 = .85(y1+y2).
    let mat =
        Transposed::from_edges(4, vec![Edge::new(0, 1, 1.0), Edge::new(0, 2, 3.0), Edge::new(1, 3, 1.0), Edge::new(2, 3, 1.0)]).unwrap();
    assert_eq!(mat.dangling, vec![3]);
    let y = [0.15, 0.85 * 0.25 * 0.15, 0.85 * 0.75 * 0.15, 0.85 * (0.85 * 0.15)];
    let s: f64 = y.iter().sum();
    let want: Vec<f64> = y.iter().map(|v| v / s).collect();
    let got = solve(&mat, &[1.0, 0.0, 0.0, 0.0], &opts(), None).unwrap();
    close(&got.t, &want, 1e-12);
    // and the mix weight of a one-hot solution is |y|
    assert!((mix_weight(&mat, &got.t, 0.15) - s).abs() < 1e-12);
}

#[test]
fn builder_merges_duplicates_drops_self_edges_and_normalises() {
    let mat = Transposed::from_edges(
        3,
        vec![
            Edge::new(0, 1, 1.0),
            Edge::new(0, 1, 2.0),
            Edge::new(0, 0, 9.0),
            Edge::new(0, 2, 1.0),
            Edge::new(2, 1, 0.0),
            Edge::new(1, 2, f64::NAN),
        ],
    )
    .unwrap();
    // transpose rows: row 1 = [(src 0, .75)], row 2 = [(src 0, .25)]
    assert_eq!(mat.row_ptr, vec![0, 0, 1, 2]);
    assert_eq!(mat.col, vec![0, 0]);
    assert_eq!(mat.val, vec![0.75, 0.25]);
    assert_eq!(mat.dangling, vec![1, 2]);
    assert_eq!(Transposed::from_edges(2, vec![Edge::new(0, 2, 1.0)]), Err(Error::OutOfRange { id: 2, n: 2 }));
}

#[test]
fn sums_to_one_and_is_non_negative() {
    let mut rng = Rng::new(11);
    let n = 500;
    let edges = random_edges(&mut rng, n, 3000);
    let mat = Transposed::from_edges(n, edges).unwrap();
    let got = solve(&mat, &seeds_p(n, &[1, 2, 3]), &Options::default(), None).unwrap();
    let s: f64 = got.t.iter().sum();
    assert!((s - 1.0).abs() < 1e-12, "sum {s}");
    assert!(got.t.iter().all(|&x| x >= 0.0));
    assert!(got.converged);
    assert!(got.iterations < 200);
}

#[test]
fn an_empty_row_gets_no_trust() {
    // 3 is trusted by nobody and is not a seed.
    let mat =
        Transposed::from_edges(4, vec![Edge::new(0, 1, 1.0), Edge::new(1, 0, 1.0), Edge::new(3, 0, 1.0), Edge::new(1, 2, 1.0)]).unwrap();
    assert_eq!(mat.row_ptr[3], mat.row_ptr[4]);
    let got = solve(&mat, &[1.0, 0.0, 0.0, 0.0], &opts(), None).unwrap();
    assert_eq!(got.t[3], 0.0);
    assert!(got.t[2] > 0.0);
}

#[test]
fn an_isolated_seed_keeps_its_own_mass() {
    // Seed 3 has no edges at all: it is dangling, and everything it has returns to the seeds.
    let edges = vec![Edge::new(0, 1, 1.0), Edge::new(1, 2, 1.0), Edge::new(2, 0, 1.0)];
    let mat = Transposed::from_edges(4, edges.clone()).unwrap();
    let only = solve(&mat, &[0.0, 0.0, 0.0, 1.0], &opts(), None).unwrap();
    close(&only.t, &[0.0, 0.0, 0.0, 1.0], 1e-15);
    let both = solve(&mat, &[1.0, 0.0, 0.0, 1.0], &opts(), None).unwrap();
    close(&both.t, &dense_reference(4, &edges, &[1.0, 0.0, 0.0, 1.0], 0.15), 1e-9);
    assert!((both.t.iter().sum::<f64>() - 1.0).abs() < 1e-12);
}

#[test]
fn bit_identical_for_1_2_and_8_threads() {
    let mut rng = Rng::new(3);
    // Big enough for several reduction chunks (16,384) and many row ranges.
    let n = 100_000;
    let edges: Vec<Edge> = (0..400_000)
        .map(|_| {
            let src = rng.below(n as u64) as u32;
            let dst = (n as f64 * rng.unit().powi(3)) as u32; // skewed towards low ids
            Edge::new(src, dst, 1.0 + rng.below(5) as f64)
        })
        .collect();
    let p = seeds_p(n, &[0, 17, 4242]);
    let run = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
        pool.install(|| {
            let mat = Transposed::from_edges(n, edges.clone()).unwrap();
            let single = solve(&mat, &p, &Options::default(), None).unwrap();
            let mut ps = vec![0.0; n * 3];
            for (s, &seed) in [0usize, 17, 4242].iter().enumerate() {
                ps[seed * 3 + s] = 1.0;
            }
            let multi = solve_multi(&mat, &ps, 3, &Options::default(), None).unwrap();
            (mat, single, multi)
        })
    };
    let (m1, s1, x1) = run(1);
    for threads in [2, 8] {
        let (m, s, x) = run(threads);
        assert_eq!(m, m1, "matrix differs with {threads} threads");
        assert_eq!(s.iterations, s1.iterations);
        assert!(s.t.iter().zip(&s1.t).all(|(a, b)| a.to_bits() == b.to_bits()), "single solve differs with {threads} threads");
        assert!(x.t.iter().zip(&x1.t).all(|(a, b)| a.to_bits() == b.to_bits()), "multi solve differs with {threads} threads");
    }
}

#[test]
fn builder_does_not_depend_on_input_order() {
    let mut rng = Rng::new(5);
    let n = 1000;
    let mut edges = random_edges(&mut rng, n, 20_000);
    // duplicates in different orders
    let dup: Vec<Edge> = edges[..5000].to_vec();
    edges.extend(dup);
    let a = Transposed::from_edges(n, edges.clone()).unwrap();
    edges.reverse();
    let b = Transposed::from_edges(n, edges).unwrap();
    assert_eq!(a, b);
}

#[test]
fn multi_columns_equal_single_solves() {
    let mut rng = Rng::new(23);
    let n = 300;
    let edges = random_edges(&mut rng, n, 1500);
    let mat = Transposed::from_edges(n, edges).unwrap();
    let seeds = [4usize, 9, 120, 299];
    let k = seeds.len();
    let mut ps = vec![0.0; n * k];
    for (s, &seed) in seeds.iter().enumerate() {
        ps[seed * k + s] = 1.0;
    }
    let multi = solve_multi(&mat, &ps, k, &opts(), None).unwrap();
    assert!(multi.converged);
    for (s, &seed) in seeds.iter().enumerate() {
        let single = solve(&mat, &seeds_p(n, &[seed]), &opts(), None).unwrap();
        close(&multi.column(s), &single.t, 1e-10);
    }
}

#[test]
fn per_seed_parts_sum_to_the_uniform_solution() {
    let mut rng = Rng::new(29);
    let n = 400;
    let edges = random_edges(&mut rng, n, 1200); // sparse: plenty of dangling accounts
    let mat = Transposed::from_edges(n, edges).unwrap();
    assert!(!mat.dangling.is_empty());
    let seeds = [0usize, 50, 51, 300, 399];
    let k = seeds.len();
    let mut ps = vec![0.0; n * k];
    for (s, &seed) in seeds.iter().enumerate() {
        ps[seed * k + s] = 1.0;
    }
    let multi = solve_multi(&mat, &ps, k, &opts(), None).unwrap();
    let parts = per_seed(&mat, &multi, 0.15);
    let summed: Vec<f64> = parts.chunks(k).map(|r| r.iter().sum()).collect();
    let uniform = solve(&mat, &seeds_p(n, &seeds), &opts(), None).unwrap();
    // Exact in real arithmetic; c_ij is stored as f32, so a row of C sums to 1 only to about
    // 1e-7, and the identity holds to about 1e-8 here.
    close(&summed, &uniform.t, 1e-8);
    // and a plain average of the one-hot solutions is not the answer when dangling mass differs
    let plain: Vec<f64> = multi.t.chunks(k).map(|r| r.iter().sum::<f64>() / k as f64).collect();
    let gap: f64 = plain.iter().zip(&uniform.t).map(|(a, b)| (a - b).abs()).sum();
    assert!(gap > 1e-6, "expected the dangling weights to matter, gap {gap}");
}

#[test]
fn warm_start_reaches_the_same_answer_in_fewer_steps() {
    let mut rng = Rng::new(31);
    let n = 2000;
    let edges = random_edges(&mut rng, n, 12_000);
    let mat = Transposed::from_edges(n, edges.clone()).unwrap();
    let p = seeds_p(n, &[1, 2]);
    let cold = solve(&mat, &p, &Options::default(), None).unwrap();
    // perturb the graph a little, as one month to the next
    let mut more = edges;
    more.extend(random_edges(&mut rng, n, 300));
    let mat2 = Transposed::from_edges(n, more).unwrap();
    let from_cold = solve(&mat2, &p, &Options::default(), None).unwrap();
    let from_warm = solve(&mat2, &p, &Options::default(), Some(&cold.t)).unwrap();
    close(&from_warm.t, &from_cold.t, 1e-8);
    assert!(from_warm.iterations < from_cold.iterations, "{} vs {}", from_warm.iterations, from_cold.iterations);
}

#[test]
fn rejects_bad_inputs() {
    let mat = Transposed::from_edges(2, vec![Edge::new(0, 1, 1.0)]).unwrap();
    assert_eq!(solve(&mat, &[0.0, 0.0], &opts(), None).unwrap_err(), Error::BadPreTrust);
    assert_eq!(solve(&mat, &[1.0], &opts(), None).unwrap_err(), Error::Length { expected: 2, got: 1 });
    assert_eq!(solve(&mat, &[1.0, 0.0], &opts(), Some(&[1.0])).unwrap_err(), Error::Length { expected: 2, got: 1 });
    assert_eq!(solve(&mat, &[1.0, -1.0], &opts(), None).unwrap_err(), Error::BadPreTrust);
}

#[test]
fn balanced_rows_cut_by_entries() {
    // Row 0 holds 90 entries, rows 1..=10 one each: two parts cut right after row 0.
    let mut edges: Vec<Edge> = (1..=90).map(|i| Edge::new(i, 0, 1.0)).collect();
    edges.extend((1..=10).map(|j| Edge::new(0, j, 1.0)));
    let mat = Transposed::from_edges(91, edges).unwrap();
    let cuts = mat.balanced_rows(2);
    assert_eq!(cuts.first(), Some(&0));
    assert_eq!(cuts.last(), Some(&91));
    assert_eq!(cuts, vec![0, 1, 91]);
}
