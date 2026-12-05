mod common;

use common::Random;
use nalgebra::{DMatrix, DVector};
use sketch_solver::sparse::Symbolic;

type Row = Vec<(usize, f64)>;

/// Sparse rows over `columns` columns, scaled from 1e-3 to 1e3, some of them sums of earlier rows and some columns copies of others.
fn sparse_rows(random: &mut Random, columns: usize) -> Vec<Row> {
    let count = 1 + random.below(columns + columns / 2 + 1);
    let mut rows: Vec<Vec<f64>> = Vec::new();
    for _ in 0..count {
        let mut row = vec![0.0; columns];
        if rows.len() >= 2 && random.below(4) == 0 {
            let (a, b) = (random.below(rows.len()), random.below(rows.len()));
            let factor = random.range(-2.0, 2.0);
            for c in 0..columns {
                row[c] = factor.mul_add(rows[b][c], rows[a][c]);
            }
        } else {
            for _ in 0..1 + random.below(4) {
                row[random.below(columns)] = random.range(-1.0, 1.0);
            }
            let scale = 10_f64.powf(random.range(-3.0, 3.0));
            for v in &mut row {
                *v *= scale;
            }
        }
        rows.push(row);
    }
    if columns >= 2 && random.below(3) == 0 {
        let (from, to) = (random.below(columns), random.below(columns));
        let factor = random.range(-3.0, 3.0);
        for row in &mut rows {
            row[to] = row[from] * factor;
        }
    }
    rows.into_iter()
        .map(|row| {
            row.into_iter()
                .enumerate()
                .filter(|&(_, v)| v != 0.0)
                .collect()
        })
        .collect()
}

fn dense(rows: &[Row], columns: usize) -> DMatrix<f64> {
    let mut m = DMatrix::zeros(rows.len(), columns);
    for (r, row) in rows.iter().enumerate() {
        for &(c, v) in row {
            m[(r, c)] = v;
        }
    }
    m
}

#[test]
fn sparse_cholesky_solves_like_a_dense_one_and_refuses_indefinite_matrices() {
    let mut random = Random::new(0x5eed_c401);
    let mut solved = 0;
    for case in 0..300 {
        let n = 1 + random.below(40);
        let rows = sparse_rows(&mut random, n);
        let cliques: Vec<Vec<usize>> = rows
            .iter()
            .map(|row| row.iter().map(|&(c, _)| c).collect())
            .collect();
        let symbolic = Symbolic::new(n, cliques.iter().map(Vec::as_slice));
        let jacobian = dense(&rows, n);
        let mut matrix = jacobian.transpose() * &jacobian;
        let damping = 10_f64.powf(random.range(-7.0, 0.0)) * matrix.diagonal().max().max(1.0);
        for i in 0..n {
            matrix[(i, i)] += damping;
        }
        let indefinite = case % 5 == 0;
        if indefinite {
            let i = random.below(n);
            matrix[(i, i)] = -1.0;
        }
        let mut values = vec![0.0; symbolic.entries()];
        for a in 0..n {
            for b in 0..n {
                if matrix[(a, b)] != 0.0 {
                    let at = symbolic
                        .entry(a, b)
                        .expect("the structure holds every pair the rows join");
                    values[at] = matrix[(a, b)];
                }
            }
        }
        let factor = symbolic.factor(&values);
        if indefinite {
            assert!(factor.is_none(), "case {case} is indefinite");
            continue;
        }
        let condition = {
            let eigen = matrix.clone().symmetric_eigen().eigenvalues;
            eigen.max() / eigen.min()
        };
        if condition > 1e8 {
            continue;
        }
        let factor = factor.unwrap_or_else(|| panic!("case {case} is positive definite"));
        let b: Vec<f64> = (0..n).map(|_| random.range(-1.0, 1.0)).collect();
        let sparse = DVector::from_vec(factor.solve(&b));
        let reference = matrix
            .cholesky()
            .expect("the dense factor exists for a positive definite matrix")
            .solve(&DVector::from_vec(b));
        let error = (&sparse - &reference).norm() / reference.norm();
        assert!(error < 1e-6, "case {case}: relative error {error}");
        solved += 1;
    }
    assert!(solved > 150, "only {solved} cases compared");
}
