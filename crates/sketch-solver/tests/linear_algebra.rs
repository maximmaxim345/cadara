// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;

use common::Random;
use nalgebra::{DMatrix, DVector};
use sketch_solver::rank::Triangular;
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

/// The values of several matrices side by side, as a factorization takes them.
fn lanes<const LANES: usize>(matrices: [&Vec<f64>; LANES]) -> Vec<[f64; LANES]> {
    (0..matrices[0].len())
        .map(|at| matrices.map(|m| m[at]))
        .collect()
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
        let b: Vec<f64> = (0..n).map(|_| random.range(-1.0, 1.0)).collect();
        let [sparse] = symbolic.factor(lanes([&values])).solve(&b);
        // Half of the other matrices are indefinite, which leaves the first as it is.
        let mut other = values.clone();
        other[symbolic.entry(0, 0).expect("every diagonal is stored")] *=
            if case % 2 == 0 { -1.0 } else { 3.0 };
        let [alone] = symbolic.factor(lanes([&other])).solve(&b);
        let bits = |x: &Option<Vec<f64>>| {
            x.as_ref()
                .map(|x| x.iter().map(|v| v.to_bits()).collect::<Vec<_>>())
        };
        for (pair, expected) in [
            (symbolic.factor(lanes([&values, &other])), [&sparse, &alone]),
            (symbolic.factor(lanes([&other, &values])), [&alone, &sparse]),
        ] {
            let solved = pair.solve(&b);
            assert_eq!(bits(&solved[0]), bits(expected[0]), "case {case}");
            assert_eq!(bits(&solved[1]), bits(expected[1]), "case {case}");
        }
        if indefinite {
            assert!(sparse.is_none(), "case {case} is indefinite");
            continue;
        }
        let condition = {
            let eigen = matrix.clone().symmetric_eigen().eigenvalues;
            eigen.max() / eigen.min()
        };
        if condition > 1e8 {
            continue;
        }
        let sparse = sparse.unwrap_or_else(|| panic!("case {case} is positive definite"));
        let sparse = DVector::from_vec(sparse);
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

#[test]
fn rank_null_space_and_motions_match_a_dense_svd_away_from_the_tolerance() {
    let mut random = Random::new(0x5eed_9a4c);
    let mut compared = 0;
    for case in 0..400 {
        let n = 1 + random.below(30);
        let rows = sparse_rows(&mut random, n);
        let jacobian = dense(&rows, n);
        let tolerance = if case % 2 == 0 { 1e-8 } else { 1e-4 };
        let mut square = DMatrix::zeros(rows.len().max(n), n);
        square.rows_mut(0, rows.len()).copy_from(&jacobian);
        let svd = square.svd(false, true);
        let singular = &svd.singular_values;
        if singular
            .iter()
            .any(|&s| s > tolerance / 30.0 && s < tolerance * 30.0)
        {
            continue;
        }
        let v_t = svd.v_t.expect("the decomposition was asked for V");
        let mut reference = DMatrix::identity(n, n);
        let mut rank = 0;
        for k in 0..singular.len() {
            if singular[k] > tolerance {
                let v = v_t.row(k).transpose();
                reference -= &v * v.transpose();
                rank += 1;
            }
        }
        let reduced = Triangular::new(n, &rows, tolerance);
        assert_eq!(reduced.rank(), rank, "case {case}");
        let null = reduced.null_space();
        assert_eq!(null.len(), n - rank, "case {case}");
        let basis = DMatrix::from_fn(n, null.len(), |r, c| null[c][r]);
        let gram = basis.transpose() * &basis;
        let orthogonality = (gram - DMatrix::identity(null.len(), null.len())).amax();
        assert!(
            orthogonality < 1e-8,
            "case {case}: basis off by {orthogonality}"
        );
        let projector = &basis * basis.transpose();
        let difference = (projector - &reference).amax();
        assert!(
            difference < 1e-6,
            "case {case}: projector off by {difference}"
        );
        let motions = dense(&Triangular::motions(n, &rows, tolerance), 2 * n);
        let difference = (&motions * motions.transpose() - reference).amax();
        assert!(
            difference < 1e-6,
            "case {case}: motions off by {difference}"
        );
        compared += 1;
    }
    assert!(compared > 200, "only {compared} cases compared");
}

#[test]
fn a_long_chain_moves_each_column_along_few_directions() {
    let mut random = Random::new(0x5eed_c4a1);
    let n = 4000;
    // Each row ties two neighbors in the chain, as a length does two corners.
    let rows: Vec<Row> = (0..n - 3)
        .step_by(2)
        .map(|c| {
            (c..c + 4)
                .map(|column| (column, random.range(0.2, 1.0)))
                .collect()
        })
        .collect();
    let motions = Triangular::motions(n, &rows, 1e-8);
    let entries: usize = motions.iter().map(Vec::len).sum();
    assert!(entries < 40 * n, "{entries} entries for {n} columns");
    // The squares of a projection sum to how many directions it keeps, here one per column no row holds.
    let squares: f64 = motions
        .iter()
        .flatten()
        .map(|(_, share)| share * share)
        .sum();
    let left: f64 = (rows.len()..n).map(|_| 1.0).sum();
    assert!(
        (squares - left).abs() < 1e-6,
        "{squares} for {left} directions"
    );
    for row in &rows {
        let mut moved = vec![0.0; n + rows.len()];
        for &(column, v) in row {
            for &(k, share) in &motions[column] {
                moved[k] += v * share;
            }
        }
        assert!(moved.iter().all(|m: &f64| m.abs() < 1e-9));
    }
}
