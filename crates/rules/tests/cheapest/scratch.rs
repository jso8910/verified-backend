use super::*;
use rules::compiler::MAX_REWRITES;
#[test]
fn opus() {
    let text = std::fs::read_to_string(std::env::var("OPUS").unwrap()).unwrap();
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move |n: usize| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed >> 20) as usize % n };
    let numbers = [0, 1, -1, 5, 2, 31, 255, 2047, 2048, -2048, 4096, 0x1234_5678, -0x8000_0000];
    use Comparison::*;
    let kinds = [Eq, Ne, LessUnsigned, LessSigned, LessEqualUnsigned, LessEqualSigned, GreaterUnsigned, GreaterSigned, GreaterEqualUnsigned, GreaterEqualSigned];
    use Binary::*;
    let ops = [Add, Sub, Xor, And, Or, ShiftLeft, ShiftRightLogical, ShiftRightArithmetic, Mul];
    fn tree(next: &mut dyn FnMut(usize) -> usize, depth: usize, c: &(&[i64], &[Comparison], &[Binary])) -> Rc<Tree> {
        let what = if depth == 0 { next(2) } else { 2 + next(8) };
        let leaf = |next: &mut dyn FnMut(usize) -> usize| { let d = next(depth.max(1)); tree(next, d, c) };
        let compare = |next: &mut dyn FnMut(usize) -> usize| { let a = leaf(next); let b = leaf(next); node(Operation::Compare(c.1[next(c.1.len())]), &[&a, &b]) };
        match what {
            0 => Rc::new(register(next(3) as u32)),
            1 => Rc::new(literal(c.0[next(c.0.len())])),
            2..=5 => { let k = compare(next); let a = leaf(next); let b = leaf(next); choice(&k, &a, &b) }
            6 | 7 => compare(next),
            _ => { let a = leaf(next); let b = leaf(next); node(Operation::Binary(c.2[next(c.2.len())]), &[&a, &b]) }
        }
    }
    with_toy((isa_riscv::machine(), isa_riscv::abi::ilp32()), &[], &text, |model, rules| {
        let compiler = Compiler::new(model, rules).unwrap();
        let is_used = vec![true; compiler.rules().count()];
        let (mut asked, mut none, mut limited, start) = (0, 0, 0, std::time::Instant::now());
        for count in 0..1500 {
            let t = tree(&mut next, 1 + count % 3, &(&numbers, &kinds, &ops));
            compiler.set_limits(rules::compiler::MAX_STEPS, MAX_REWRITES);
            match compiler.costs(&is_used, &t, &[], None, everything(0)) {
                Ok(cases) if cases.len() == 1 => { asked += 1; limited += usize::from(cases[0].is_estimate); costs(&compiler, &t, &[]); }
                _ => none += 1,
            }
        }
        println!("ASKED {asked}, without one answer {none}, estimates {limited}, {:?}", start.elapsed());
    });
}
