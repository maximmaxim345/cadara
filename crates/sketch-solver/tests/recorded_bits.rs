//! Solves end on the recorded bits on every platform.
//!
//! Saved sketches replay through these solves, so a change that makes this fail changes projects already saved (`docs/specs/saved-format.md` section 13).

#[allow(clippy::disallowed_methods)]
mod common;

use common::samples::{creeping, mixed, Sample, STRUCTURES};
use sketch_solver::SolveStatus;
use wasm_bindgen_test::wasm_bindgen_test;

/// The FNV-1a hash of the bits a solve of `sample` ends on.
fn solved(mut sample: Sample) -> u64 {
    let result = sample.sys.solve();
    let converged = u64::from(result.status == SolveStatus::Converged);
    [converged, result.residual.to_bits()]
        .into_iter()
        .chain(sample.bits())
        .flat_map(u64::to_le_bytes)
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

fn assert_recorded(recorded: &[u64], samples: impl Iterator<Item = Sample>) {
    let solved: Vec<u64> = samples.map(solved).collect();
    let changed: Vec<usize> = (0..recorded.len().max(solved.len()))
        .filter(|&at| recorded.get(at) != solved.get(at))
        .collect();
    assert!(
        changed.is_empty(),
        "solves {changed:?} end on other bits: {solved:#x?}"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn every_constraint_kind_solves_to_its_recorded_bits() {
    assert_recorded(
        &MIXED,
        (0..STRUCTURES).flat_map(|s| (0..3).map(move |v| mixed(s, v))),
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_creeping_solve_ends_on_its_recorded_bits() {
    assert_recorded(&CREEPING, (0..8).map(creeping));
}

const MIXED: [u64; 180] = [
    0x3251_4d98_fc25_b560,
    0x38e1_25bc_4c4b_28e6,
    0xa0af_2235_0452_cc0a,
    0x2d36_fc0a_2cdb_d73c,
    0xd0cd_4280_59aa_991c,
    0x5a15_3d84_e1aa_c684,
    0x0c3f_b19b_542f_a9a2,
    0xcc9e_b5aa_d500_8cea,
    0x1c04_41ed_1059_886c,
    0x7571_04b0_d1d7_66e3,
    0xcde2_361a_9840_d344,
    0x2049_a233_7eb3_0722,
    0xfe37_bbe7_31a8_529e,
    0x5dd9_df22_178d_6dc8,
    0xa0c7_14a7_f4b1_704a,
    0xdb3c_7c2f_4004_ef6d,
    0x1eee_da6b_a467_f3fb,
    0x7f3f_d1c1_7752_8e00,
    0x0399_fee7_4816_90ad,
    0x8e19_d353_8ffd_5538,
    0x95bc_a844_37af_d3c9,
    0xfa21_4290_0572_53b3,
    0x5c0f_2106_0996_c8fe,
    0x9dbc_e252_0983_c8d7,
    0x5825_63fa_cbf1_b9d1,
    0x973e_12cc_0311_be04,
    0x3c70_5340_e078_e743,
    0x4776_3a27_cef8_bc81,
    0x1fc6_702e_26fa_7323,
    0xd65a_0e08_02f3_48d3,
    0x572c_3886_d678_b359,
    0x0858_a3e3_83bf_107e,
    0xb914_3855_2079_4679,
    0x5382_6082_f847_4eb6,
    0x85f7_8b9d_2f42_eda1,
    0x23a9_b3f5_8aa9_1dac,
    0x54fd_bc03_613c_80c4,
    0x0117_69c9_306a_a94d,
    0xd49c_9336_3a47_516a,
    0xf518_7e7c_bbf4_8b8e,
    0x4308_0c88_f8a1_a4d6,
    0xead8_32c9_1b89_4227,
    0x8c61_9e6f_35cf_6456,
    0xae03_a277_c56a_0064,
    0x2b81_b0b2_5353_e75b,
    0x246c_9c5d_ea66_049a,
    0xf5b2_27ae_9045_5f87,
    0xf0fd_b5f1_a977_ae0c,
    0x3a59_edcb_aadd_2c8f,
    0x56b5_1258_7e52_3415,
    0x8c2a_4c36_fccd_19e4,
    0x7c82_01e6_796f_dfc8,
    0xb7fa_4db0_4af6_0a0a,
    0x2b33_3706_e316_c342,
    0xf048_cd8f_4892_bc07,
    0x6c2c_6b2d_e9de_a7d4,
    0xc15e_d295_d378_7b0c,
    0x78fd_d9e5_f891_21c7,
    0xe553_6c16_c923_fdef,
    0x4bee_f840_2890_533f,
    0x0649_a169_ad79_a334,
    0xbc2c_e7ed_54c8_22fc,
    0x012a_6f12_f309_da53,
    0x786a_2f81_1bba_7899,
    0x3d84_8893_6064_4d80,
    0x3261_c2e5_0a7a_041e,
    0xc7ff_9ed0_2f73_3cde,
    0x3f33_8127_527e_c5f0,
    0x1fe1_582d_a168_7acb,
    0xc96a_629d_0557_f360,
    0x9517_96fc_be78_6022,
    0x61e1_439f_7f90_e15d,
    0x104d_a4ad_6c0a_4e0f,
    0x93f0_2ed7_88df_3772,
    0x4c57_13d0_3f31_9caf,
    0xd9e8_593e_67b9_f876,
    0xe5a8_1c4e_7756_f43a,
    0x8269_5cb0_9f54_57d2,
    0x2f98_a801_0fce_5180,
    0x9a30_e365_a0a9_64fb,
    0x8526_9a6c_aec2_2050,
    0xd048_7abf_1233_14bd,
    0x54ba_bb1c_c437_8ce3,
    0x5dc0_8a31_84e6_c1cc,
    0x2379_4abb_fc2d_8733,
    0xcc6d_ec58_6a9b_1141,
    0x5e81_57bf_523f_0fca,
    0x45a8_c87a_c906_9f59,
    0x74fa_9aaf_9e28_f92e,
    0x7560_5c5d_686d_11bc,
    0x8aee_74a7_a2d6_04c6,
    0x18e8_0467_f167_b4dc,
    0x7e91_80fd_0cc0_a815,
    0x2a27_c591_eb42_e40c,
    0x3595_e073_9c96_c712,
    0xbae8_86fc_4c4e_5489,
    0xb333_c31d_2ddb_b63b,
    0xcec8_22d3_f08f_b954,
    0x6a5c_7f36_9bda_1ee6,
    0x79df_88d4_5546_fe9c,
    0xf52e_4e47_9f2b_fba1,
    0xbbc3_a0dc_898d_451a,
    0x3202_1db0_35a3_0cbc,
    0x630b_b585_4457_070a,
    0xf6b9_d77a_b2b3_c96b,
    0xf6f4_b02b_30b0_caf7,
    0x4b53_420b_e495_4c53,
    0xebb3_33c6_534b_3a9e,
    0xd05f_731c_a05b_cdf1,
    0x9846_18cf_da8d_ebfc,
    0x6e7a_a73f_bb3a_8fc7,
    0x7f66_612c_e5a8_5cff,
    0xc336_f48a_3a0b_697a,
    0x6419_a8d6_9218_3369,
    0x5110_6996_0210_995f,
    0x7af6_0546_412e_325e,
    0xf367_21b2_e1ea_e870,
    0x1a67_69c7_40b4_54fc,
    0xf373_d680_adde_cebf,
    0x17fd_2015_05d3_81bd,
    0x6db8_18af_2a3f_ec9f,
    0x9a64_a1d7_bc88_72c7,
    0xb54f_dd89_3d47_394a,
    0x2dbd_d920_5674_482b,
    0x06e9_5803_9878_047d,
    0xcbe6_a065_164e_03ff,
    0xbd52_bbff_7d82_3282,
    0x39d1_6006_fa52_f7ae,
    0x4fec_d53b_52f5_418a,
    0xc254_ad12_d201_46a0,
    0xf4ef_8664_d86c_bacd,
    0xc03b_8c6d_6c3d_5883,
    0xe62b_cc83_6b6a_5a5d,
    0x2fbe_c350_5c9b_cc37,
    0xbe66_ed66_1131_bf66,
    0x6395_8177_cb06_ab38,
    0xee4e_6f5a_7eb9_5653,
    0xdc4b_ab45_035d_6b10,
    0x67e2_3dc1_e03e_f6c2,
    0x3c12_7883_4a4d_c27b,
    0x2847_4bc3_2151_bc28,
    0x0a7c_8a08_d178_4ec9,
    0x0503_f98f_c20a_efe1,
    0x8e50_356b_4323_2d13,
    0x5236_86d0_71a5_2028,
    0x134b_a00d_f0ef_3908,
    0x51ac_5365_ce80_d991,
    0x56aa_462d_bc54_880a,
    0xb5ae_39b2_8ec1_7b12,
    0x8dd0_e61f_a704_ff50,
    0x7ab0_26f6_4fe5_279a,
    0xaad7_b4dd_18f7_d9c5,
    0x3aaf_b63a_65c1_a20d,
    0xf8a1_03ca_2c11_4c90,
    0x8b4d_d97a_c801_4ac3,
    0x7d67_07c9_12fc_67ad,
    0xb7bb_9f84_f301_b84b,
    0xaebc_d658_893b_313c,
    0x0fea_3d7f_b544_f1b6,
    0x439f_2949_8917_1687,
    0x56e8_2341_d335_61fa,
    0x1ef3_669d_7b06_71fc,
    0x45b0_1179_0380_85cb,
    0x1b66_f4b0_0d03_e376,
    0x40d3_a054_e031_f954,
    0x7b35_be9a_b9c2_dad1,
    0x354c_1f55_0263_7bad,
    0x76da_451e_c147_b9c2,
    0x3bec_181b_022e_24e0,
    0x3c74_b8c4_1838_4276,
    0xbdb8_58a4_1867_7a30,
    0xc49c_f47e_f50b_0c6e,
    0x4e08_f9e2_4db6_85c6,
    0x951a_42ca_2c2e_0782,
    0x6cd0_0cbe_5635_1731,
    0x09c4_d5a7_3379_576a,
    0xa070_b091_ea3d_ba55,
    0x256f_c653_33af_e935,
    0x38f3_fade_09e0_fd75,
    0x8de3_b941_338e_b8f4,
];

const CREEPING: [u64; 8] = [
    0x809e_ca02_1d28_dec6,
    0x17e9_9abf_b939_a160,
    0xc7d4_3662_6c62_39f8,
    0xe60e_c1ef_4200_3cb8,
    0xb26c_5917_a25f_322b,
    0x286f_69f5_3e9c_4990,
    0x0340_166a_cbb4_ffd1,
    0x6149_d18a_4501_f48c,
];
