include "llvm/Target/Target.td"

let Namespace = "@ID@" in
  def R0 : Register<"r0">;
def GPR : RegisterClass<"@ID@", [i32], 32, (add R0)>;

def : ProcessorModel<"generic", NoSchedModel, []>;

def @ID@ : Target;
