//! Arithmetic on a 32-bit `Fixed` configuration must wrap at 32 bits so
//! results stay inside the raw range that `Fixed::new` accepts.

use resilient_runtime::fixed::Fixed;

type Q16 = Fixed<16, 16>;
type Q32 = Fixed<32, 32>;

fn raw32(raw: i64) -> Q16 {
    Q16::new(raw).expect("raw value inside the i32 storage range")
}

fn assert_in_storage_range(value: Q16) {
    assert!(
        Q16::new(value.raw()).is_some(),
        "raw {} escaped the 32-bit storage range",
        value.raw()
    );
}

#[test]
fn add_wraps_at_32_bits() {
    let max = raw32(i64::from(i32::MAX));
    let sum = max.add(raw32(1));
    assert_eq!(sum.raw(), i64::from(i32::MIN));
    assert_in_storage_range(sum);
}

#[test]
fn sub_wraps_at_32_bits() {
    let min = raw32(i64::from(i32::MIN));
    let difference = min.sub(raw32(1));
    assert_eq!(difference.raw(), i64::from(i32::MAX));
    assert_in_storage_range(difference);
}

#[test]
fn neg_of_minimum_stays_minimum() {
    let min = raw32(i64::from(i32::MIN));
    assert_eq!(min.neg().raw(), i64::from(i32::MIN));
    assert_in_storage_range(min.neg());
}

#[test]
fn mul_wraps_at_32_bits() {
    // 300.0 * 300.0 = 90000.0 needs 17 integer bits; Q16.16 has 16.
    let x = Q16::from_int(300).unwrap();
    let product = x.mul(x);
    assert_eq!(product.raw(), i64::from((90_000i64 << 16) as i32));
    assert_in_storage_range(product);
}

#[test]
fn div_wraps_at_32_bits() {
    // 30000.0 / 0.5 = 60000.0 does not fit 16 integer bits.
    let numerator = Q16::from_int(30_000).unwrap();
    let half = Q16::from_float(0.5).unwrap();
    let quotient = numerator.div(half).unwrap();
    assert_eq!(quotient.raw(), i64::from((60_000i64 << 16) as i32));
    assert_in_storage_range(quotient);
}

#[test]
fn in_range_32_bit_results_are_unchanged() {
    let a = Q16::from_float(1.5).unwrap();
    let b = Q16::from_float(-2.25).unwrap();
    assert_eq!(a.add(b).to_float(), -0.75);
    assert_eq!(a.sub(b).to_float(), 3.75);
    assert_eq!(a.mul(b).to_float(), -3.375);
    assert_eq!(b.div(a).unwrap().to_float(), -1.5);
    assert_eq!(b.neg().to_float(), 2.25);
}

#[test]
fn sixty_four_bit_configuration_still_wraps_at_64_bits() {
    let max = Q32::new(i64::MAX).unwrap();
    assert_eq!(max.add(Q32::new(1).unwrap()).raw(), i64::MIN);
    let big = Q32::from_int(1 << 20).unwrap();
    assert_eq!(big.add(big).to_int(), 1 << 21);
}
