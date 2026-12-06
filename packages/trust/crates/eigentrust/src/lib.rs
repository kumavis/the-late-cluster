//! Sparse, row-parallel, deterministic EigenTrust.
//!
//! The iteration is
//!
//! ```text
//! t' = (1 - a) · (Cᵀ t + d · p) + a · p,        d = Σ t_i over dangling i
//! ```
//!
//! where `C` is the row-normalised local trust matrix (`c_ij` is i's share of its outgoing
//! weight that goes to j), `p` the pre-trust distribution and `a` the restart weight. A
//! dangling account (no outgoing weight) gives its trust back to `p`. `t'` is renormalised to
//! sum to 1 after every step, and the loop stops when the L1 change is below the tolerance.
//!
//! The matrix is stored transposed, in CSR ([`Transposed`]): row `j` lists the sources `i`
//! that trust `j` and `c_ij`. Each output entry is an independent dot product, so the rows are
//! cut into contiguous ranges holding about the same number of *entries* (not rows) and
//! computed in parallel with rayon.
//!
//! **Determinism.** Every row is summed in stored order with an `f64` accumulator, and every
//! reduction (the dangling mass, the norm, the L1 change) is cut at fixed chunk boundaries
//! that do not depend on the thread count, with the partial sums combined in order. The
//! result is bit-identical for any number of threads.
//!
//! **Linearity.** With dangling mass returned to `p`, the fixed point is `y / |y|₁` where
//! `y = a (I - (1-a) Cᵀ)⁻¹ p` (Gleich, "PageRank beyond the web", 2015). `y` is linear in `p`,
//! so a solution for a mixed `p` is a weighted mix of the one-hot solutions, with weights
//! [`mix_weight`] recovered from each one-hot solution's own dangling mass. [`per_seed`]
//! uses that to say how much of an account's trust arrives from each seed.

use rayon::prelude::*;

/// Fixed chunk length for reductions. Never depends on the thread count.
const REDUCE_CHUNK: usize = 1 << 14;

/// The local trust matrix, transposed, in CSR.
#[derive(Clone, Debug, PartialEq)]
pub struct Transposed {
    /// Number of accounts (rows = columns).
    pub n: usize,
    /// `row_ptr[j]..row_ptr[j + 1]` are the entries of row `j` (the accounts trusting `j`).
    pub row_ptr: Vec<u64>,
    /// Source account `i` of each entry, ascending within a row.
    pub col: Vec<u32>,
    /// `c_ij`, already normalised by the source's outgoing weight.
    pub val: Vec<f32>,
    /// Accounts with no outgoing weight, ascending.
    pub dangling: Vec<u32>,
}

/// One weighted local-trust edge, `src` trusts `dst` with raw weight `w`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub src: u32,
    pub dst: u32,
    pub w: f64,
}

impl Edge {
    pub fn new(src: u32, dst: u32, w: f64) -> Self {
        Edge { src, dst, w }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Restart weight `a`.
    pub restart: f64,
    /// Stop when the L1 change between steps is below this.
    pub tolerance: f64,
    pub max_iterations: usize,
}

impl Default for Options {
    fn default() -> Self {
        Options { restart: 0.15, tolerance: 1e-9, max_iterations: 200 }
    }
}

#[derive(Clone, Debug)]
pub struct Solution {
    pub t: Vec<f64>,
    pub iterations: usize,
    /// The last L1 change.
    pub residual: f64,
    pub converged: bool,
}

#[derive(Clone, Debug)]
pub struct MultiSolution {
    /// Interleaved: entry `j * k + s` is account `j` under pre-trust vector `s`.
    pub t: Vec<f64>,
    pub k: usize,
    pub iterations: usize,
    /// The largest last L1 change over the `k` vectors.
    pub residual: f64,
    pub converged: bool,
}

impl MultiSolution {
    pub fn column(&self, s: usize) -> Vec<f64> {
        self.t.iter().skip(s).step_by(self.k).copied().collect()
    }
}

#[derive(Debug, PartialEq)]
pub enum Error {
    /// A vector's length is not the matrix's size (times k).
    Length { expected: usize, got: usize },
    /// A pre-trust vector has no positive mass, or a negative or non-finite entry.
    BadPreTrust,
    /// An edge names an account outside `0..n`.
    OutOfRange { id: u32, n: usize },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Length { expected, got } => write!(f, "vector length {got}, expected {expected}"),
            Error::BadPreTrust => write!(f, "pre-trust must be finite, non-negative and not all zero"),
            Error::OutOfRange { id, n } => write!(f, "account id {id} out of range for n = {n}"),
        }
    }
}

impl std::error::Error for Error {}

// ---------------------------------------------------------------------------------------------
// Building

impl Transposed {
    /// Build from raw weighted edges: drop self-edges and non-positive or non-finite weights,
    /// merge duplicates (summed), normalise each source's row, and transpose into CSR.
    /// Every step is parallel and the result does not depend on the input order or the thread
    /// count.
    pub fn from_edges(n: usize, mut edges: Vec<Edge>) -> Result<Transposed, Error> {
        if let Some(e) = edges.par_iter().find_any(|e| e.src as usize >= n || e.dst as usize >= n) {
            let id = if e.src as usize >= n { e.src } else { e.dst };
            return Err(Error::OutOfRange { id, n });
        }
        edges.retain(|e| e.src != e.dst && e.w.is_finite() && e.w > 0.0);
        // The weight is part of the key so duplicates are summed in one fixed order.
        edges.par_sort_unstable_by_key(|e| (e.src, e.dst, e.w.to_bits()));

        // Cut at source boundaries; each part merges and normalises its own sources.
        let cuts = cut_at_changes(&edges, |e| e.src, rayon::current_num_threads() * 4);
        let parts: Vec<Vec<(u32, u32, f32)>> = cuts.par_windows(2).map(|w| normalise_part(&edges[w[0]..w[1]])).collect();
        drop(edges);
        let mut entries: Vec<(u32, u32, f32)> = Vec::with_capacity(parts.iter().map(Vec::len).sum());
        for p in parts {
            entries.extend(p);
        }
        // (dst, src) is unique after merging, so the unstable sort is deterministic.
        entries.par_sort_unstable_by_key(|&(dst, src, _)| (dst, src));

        let row_ptr: Vec<u64> = (0..=n as u32).into_par_iter().map(|j| entries.partition_point(|e| e.0 < j) as u64).collect();
        let col: Vec<u32> = entries.par_iter().map(|e| e.1).collect();
        let val: Vec<f32> = entries.par_iter().map(|e| e.2).collect();

        let mut has_out = vec![false; n];
        for &c in &col {
            has_out[c as usize] = true;
        }
        let dangling = (0..n as u32).filter(|&i| !has_out[i as usize]).collect();
        Ok(Transposed { n, row_ptr, col, val, dangling })
    }

    pub fn nnz(&self) -> usize {
        self.col.len()
    }

    /// Row boundaries cutting the rows into about `parts` contiguous ranges of equal entry
    /// counts, found by bisecting `row_ptr`. Always starts at 0 and ends at `n`.
    pub fn balanced_rows(&self, parts: usize) -> Vec<usize> {
        let nnz = self.nnz() as u64;
        let parts = parts.max(1);
        let mut cuts = vec![0usize];
        for p in 1..parts {
            let target = nnz * p as u64 / parts as u64;
            let r = self.row_ptr.partition_point(|&x| x < target).min(self.n);
            if r > *cuts.last().unwrap() {
                cuts.push(r);
            }
        }
        if *cuts.last().unwrap() != self.n {
            cuts.push(self.n);
        }
        cuts
    }
}

/// Indices where `key` changes, roughly `parts` apart, starting at 0 and ending at `len`.
fn cut_at_changes<T, K: PartialEq>(v: &[T], key: impl Fn(&T) -> K, parts: usize) -> Vec<usize> {
    let mut cuts = vec![0usize];
    let step = v.len().div_ceil(parts.max(1)).max(1);
    let mut at = step;
    while at < v.len() {
        let mut i = at;
        while i < v.len() && key(&v[i]) == key(&v[i - 1]) {
            i += 1;
        }
        if i < v.len() && i > *cuts.last().unwrap() {
            cuts.push(i);
        }
        at = i.max(at) + step;
    }
    cuts.push(v.len());
    cuts.dedup();
    cuts
}

/// Merge duplicate (src, dst) edges of a sorted slice and normalise by each source's sum.
/// Returns (dst, src, c_ij).
fn normalise_part(edges: &[Edge]) -> Vec<(u32, u32, f32)> {
    let mut out = Vec::with_capacity(edges.len());
    let mut i = 0;
    while i < edges.len() {
        let src = edges[i].src;
        let start = out.len();
        let mut total = 0.0f64;
        while i < edges.len() && edges[i].src == src {
            let dst = edges[i].dst;
            let mut w = 0.0f64;
            while i < edges.len() && edges[i].src == src && edges[i].dst == dst {
                w += edges[i].w;
                i += 1;
            }
            total += w;
            out.push((dst, src, w));
        }
        for e in &mut out[start..] {
            e.2 /= total;
        }
    }
    out.into_iter().map(|(d, s, w)| (d, s, w as f32)).collect()
}

// ---------------------------------------------------------------------------------------------
// Deterministic reductions

fn sum_fixed(v: &[f64]) -> f64 {
    v.par_chunks(REDUCE_CHUNK).map(|c| c.iter().sum::<f64>()).collect::<Vec<_>>().into_iter().sum()
}

fn l1_diff_fixed(a: &[f64], b: &[f64]) -> f64 {
    a.par_chunks(REDUCE_CHUNK)
        .zip(b.par_chunks(REDUCE_CHUNK))
        .map(|(x, y)| x.iter().zip(y).map(|(p, q)| (p - q).abs()).sum::<f64>())
        .collect::<Vec<_>>()
        .into_iter()
        .sum()
}

/// Σ t[i] over the dangling list, in fixed chunks, combined in order.
fn dangling_mass(dangling: &[u32], t: &[f64]) -> f64 {
    dangling.par_chunks(REDUCE_CHUNK).map(|c| c.iter().map(|&i| t[i as usize]).sum::<f64>()).collect::<Vec<_>>().into_iter().sum()
}

/// Per-column versions over an interleaved vector with k columns. The result is k sums.
fn column_sums_fixed(v: &[f64], k: usize) -> Vec<f64> {
    let parts: Vec<Vec<f64>> = v
        .par_chunks(REDUCE_CHUNK * k)
        .map(|c| {
            let mut s = vec![0.0; k];
            for row in c.chunks_exact(k) {
                for (a, x) in s.iter_mut().zip(row) {
                    *a += x;
                }
            }
            s
        })
        .collect();
    fold_columns(parts, k)
}

fn column_l1_diff_fixed(a: &[f64], b: &[f64], k: usize) -> Vec<f64> {
    let parts: Vec<Vec<f64>> = a
        .par_chunks(REDUCE_CHUNK * k)
        .zip(b.par_chunks(REDUCE_CHUNK * k))
        .map(|(x, y)| {
            let mut s = vec![0.0; k];
            for (rx, ry) in x.chunks_exact(k).zip(y.chunks_exact(k)) {
                for c in 0..k {
                    s[c] += (rx[c] - ry[c]).abs();
                }
            }
            s
        })
        .collect();
    fold_columns(parts, k)
}

fn column_dangling_mass(dangling: &[u32], t: &[f64], k: usize) -> Vec<f64> {
    let parts: Vec<Vec<f64>> = dangling
        .par_chunks(REDUCE_CHUNK)
        .map(|c| {
            let mut s = vec![0.0; k];
            for &i in c {
                let row = &t[i as usize * k..(i as usize + 1) * k];
                for (a, x) in s.iter_mut().zip(row) {
                    *a += x;
                }
            }
            s
        })
        .collect();
    fold_columns(parts, k)
}

fn fold_columns(parts: Vec<Vec<f64>>, k: usize) -> Vec<f64> {
    let mut s = vec![0.0; k];
    for p in parts {
        for (a, x) in s.iter_mut().zip(p) {
            *a += x;
        }
    }
    s
}

// ---------------------------------------------------------------------------------------------
// Products

/// Split `out` (rows of `width` values each) at the given row cuts.
fn split_rows<'a>(mut out: &'a mut [f64], cuts: &[usize], width: usize) -> Vec<&'a mut [f64]> {
    let mut parts = Vec::with_capacity(cuts.len());
    for w in cuts.windows(2) {
        let (a, b) = out.split_at_mut((w[1] - w[0]) * width);
        parts.push(a);
        out = b;
    }
    parts
}

impl Transposed {
    fn cuts(&self) -> Vec<usize> {
        self.balanced_rows(rayon::current_num_threads() * 8)
    }

    /// out = Cᵀ t. Each row summed in stored order with an f64 accumulator.
    pub fn mul(&self, t: &[f64], out: &mut [f64]) {
        let cuts = self.cuts();
        split_rows(out, &cuts, 1).into_par_iter().zip(cuts.par_windows(2)).for_each(|(o, w)| {
            for (r, slot) in (w[0]..w[1]).zip(o.iter_mut()) {
                let (a, b) = (self.row_ptr[r] as usize, self.row_ptr[r + 1] as usize);
                let mut acc = 0.0f64;
                for e in a..b {
                    acc += self.val[e] as f64 * t[self.col[e] as usize];
                }
                *slot = acc;
            }
        });
    }

    /// out = Cᵀ t for k interleaved vectors.
    pub fn mul_multi(&self, t: &[f64], out: &mut [f64], k: usize) {
        let cuts = self.cuts();
        split_rows(out, &cuts, k).into_par_iter().zip(cuts.par_windows(2)).for_each(|(o, w)| {
            for (r, slot) in (w[0]..w[1]).zip(o.chunks_exact_mut(k)) {
                slot.fill(0.0);
                let (a, b) = (self.row_ptr[r] as usize, self.row_ptr[r + 1] as usize);
                for e in a..b {
                    let v = self.val[e] as f64;
                    let src = &t[self.col[e] as usize * k..(self.col[e] as usize + 1) * k];
                    for (acc, x) in slot.iter_mut().zip(src) {
                        *acc += v * x;
                    }
                }
            }
        });
    }
}

// ---------------------------------------------------------------------------------------------
// Solving

fn normalised(p: &[f64]) -> Result<Vec<f64>, Error> {
    if p.iter().any(|x| !x.is_finite() || *x < 0.0) {
        return Err(Error::BadPreTrust);
    }
    let s = sum_fixed(p);
    if s <= 0.0 {
        return Err(Error::BadPreTrust);
    }
    Ok(p.par_iter().map(|x| x / s).collect())
}

/// Solve for one pre-trust vector `p` (normalised here). `warm` is a starting vector (for
/// example last month's answer); `None` starts from `p`. A warm start of the wrong length,
/// or with no positive mass, is an error.
pub fn solve(m: &Transposed, p: &[f64], opts: &Options, warm: Option<&[f64]>) -> Result<Solution, Error> {
    if p.len() != m.n {
        return Err(Error::Length { expected: m.n, got: p.len() });
    }
    let p = normalised(p)?;
    let mut t = match warm {
        Some(w) if w.len() != m.n => return Err(Error::Length { expected: m.n, got: w.len() }),
        Some(w) => normalised(w)?,
        None => p.clone(),
    };
    let a = opts.restart;
    let mut next = vec![0.0f64; m.n];
    let mut residual = f64::INFINITY;
    let mut iterations = 0;
    while iterations < opts.max_iterations {
        iterations += 1;
        let d = dangling_mass(&m.dangling, &t);
        m.mul(&t, &mut next);
        next.par_iter_mut().zip(p.par_iter()).for_each(|(x, &pi)| {
            *x = (1.0 - a) * (*x + d * pi) + a * pi;
        });
        let s = sum_fixed(&next);
        next.par_iter_mut().for_each(|x| *x /= s);
        residual = l1_diff_fixed(&next, &t);
        std::mem::swap(&mut t, &mut next);
        if residual < opts.tolerance {
            break;
        }
    }
    Ok(Solution { t, iterations, residual, converged: residual < opts.tolerance })
}

/// Solve for `k` pre-trust vectors at once. `ps` is interleaved (entry `j * k + s`), each
/// column normalised here. Each column follows exactly the iteration of [`solve`] (its
/// dangling mass returns to its own `p`), and all columns stop together when the largest L1
/// change is below the tolerance. `warm` is interleaved too.
pub fn solve_multi(m: &Transposed, ps: &[f64], k: usize, opts: &Options, warm: Option<&[f64]>) -> Result<MultiSolution, Error> {
    if k == 0 || ps.len() != m.n * k {
        return Err(Error::Length { expected: m.n * k.max(1), got: ps.len() });
    }
    if ps.iter().any(|x| !x.is_finite() || *x < 0.0) {
        return Err(Error::BadPreTrust);
    }
    let normalise_cols = |v: &mut [f64]| -> Result<(), Error> {
        let s = column_sums_fixed(v, k);
        if s.iter().any(|&x| x <= 0.0) {
            return Err(Error::BadPreTrust);
        }
        v.par_chunks_mut(k).for_each(|row| {
            for (x, d) in row.iter_mut().zip(&s) {
                *x /= d;
            }
        });
        Ok(())
    };
    let mut p = ps.to_vec();
    normalise_cols(&mut p)?;
    let mut t = match warm {
        Some(w) if w.len() != m.n * k => return Err(Error::Length { expected: m.n * k, got: w.len() }),
        Some(w) => {
            let mut w = w.to_vec();
            normalise_cols(&mut w)?;
            w
        }
        None => p.clone(),
    };
    let a = opts.restart;
    let mut next = vec![0.0f64; m.n * k];
    let mut residual = f64::INFINITY;
    let mut iterations = 0;
    while iterations < opts.max_iterations {
        iterations += 1;
        let d = column_dangling_mass(&m.dangling, &t, k);
        m.mul_multi(&t, &mut next, k);
        next.par_chunks_mut(k).zip(p.par_chunks(k)).for_each(|(x, pi)| {
            for c in 0..k {
                x[c] = (1.0 - a) * (x[c] + d[c] * pi[c]) + a * pi[c];
            }
        });
        normalise_cols(&mut next).expect("a step keeps positive mass in every column");
        residual = column_l1_diff_fixed(&next, &t, k).into_iter().fold(0.0, f64::max);
        std::mem::swap(&mut t, &mut next);
        if residual < opts.tolerance {
            break;
        }
    }
    Ok(MultiSolution { t, k, iterations, residual, converged: residual < opts.tolerance })
}

/// The weight of a solution `t_s` (for pre-trust `p_s`) when solutions are mixed: `|y_s|₁`,
/// the mass of the unnormalised linear solution, which is `a / (a + (1 - a) · d_s)` where
/// `d_s` is the dangling mass of `t_s`. The solution for `p = Σ_s c_s p_s` is
/// `Σ_s c_s w_s t_s / Σ_s c_s w_s`.
pub fn mix_weight(m: &Transposed, t_s: &[f64], restart: f64) -> f64 {
    let d = dangling_mass(&m.dangling, t_s);
    restart / (restart + (1.0 - restart) * d)
}

/// Per-seed decomposition of a uniform-over-seeds solution from the one-hot solutions in a
/// [`MultiSolution`] (column `s` solved with `p = e_seed_s`). Returns, interleaved like the
/// input, the part of each account's trust that arrives from each seed; the k parts of
/// account `j` sum to its trust under the uniform `p`.
pub fn per_seed(m: &Transposed, multi: &MultiSolution, restart: f64) -> Vec<f64> {
    let k = multi.k;
    let d = column_dangling_mass(&m.dangling, &multi.t, k);
    let w: Vec<f64> = d.iter().map(|&d| restart / (restart + (1.0 - restart) * d)).collect();
    let total: f64 = w.iter().sum();
    let scale: Vec<f64> = w.iter().map(|x| x / total).collect();
    let mut out = multi.t.clone();
    out.par_chunks_mut(k).for_each(|row| {
        for (x, s) in row.iter_mut().zip(&scale) {
            *x *= s;
        }
    });
    out
}

#[cfg(test)]
mod tests;
