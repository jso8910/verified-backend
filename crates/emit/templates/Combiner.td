// The combining rules of LLVM that this target uses. They are the same for
// every ISA. What the ISA can do, LLVM's code asks LegalizerInfo.cpp.
//
// The LLM's own combining rules will not be here, but in the tables of Rules.cpp:
// see docs/decisions.md in verified-backend.

include "Target.td"
include "llvm/Target/GlobalISel/Combine.td"

// The legalizer can still change all that these make.
def @ID@PreLegalizerCombiner
    : GICombiner<"@ID@PreLegalizerCombinerImpl", [all_combines]> {
  // Combiner.cpp leaves out some operations first.
  let CombineAllMethodName = "tryCombineAllImpl";
}

// These clean up after the legalizer. They must make only legal operations, so
// this cannot be all_combines.
def @ID@PostLegalizerCombiner
    : GICombiner<"@ID@PostLegalizerCombinerImpl",
                 [copy_prop, identity_combines, constant_fold_binops,
                  commute_constant_to_rhs, sub_to_add, mul_to_shl,
                  shift_immed_chain, ptr_add_immed_chain, combines_for_extload,
                  sext_trunc_sextload, sext_inreg_of_load, redundant_and,
                  redundant_or, redundant_sext_inreg, overlapping_and,
                  xor_of_and_with_same_reg, icmp_to_true_false_known_bits,
                  not_cmp_fold]> {
  let CombineAllMethodName = "tryCombineAllImpl";
}
