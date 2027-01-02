// Takes the place of Rules.inc in Rules.cpp: the same names, but everything comes
// from a library.

cl::opt<std::string>
    RulesFile("@NAME@-rules",
              cl::desc("Library with the rules, from `vb trial-rules`"));

/// `vb trial-rules` looks for it in the object file, to see which build this is.
LLVM_ATTRIBUTE_USED const char Fingerprint[] = VB_FINGERPRINT;

/// Every problem is an error. Without rules, or with those of another build, the
/// result would say nothing about the rules of the trial.
const RuleTable &loadRules() {
  if (RulesFile.empty())
    reportFatalUsageError("this compiler for trials has no rules of its own: "
                          "name a library from `vb trial-rules` with "
                          "-@NAME@-rules, in clang after -mllvm");
  // The system would look for a name without a folder somewhere else. Clang stops
  // if a target asks for the current folder, so the name stays relative.
  std::string Path = RulesFile;
  if (!StringRef(Path).contains('/'))
    Path = "./" + Path;
  std::string Error;
  auto Library =
      sys::DynamicLibrary::getPermanentLibrary(Path.c_str(), &Error);
  if (!Library.isValid())
    reportFatalUsageError("cannot load the rules: " + Twine(Error));
  // First the text, which has the same form in every version.
  auto *Found = static_cast<const char *>(
      Library.getAddressOfSymbol("vbTrialFingerprint"));
  void *Table = Library.getAddressOfSymbol("vbTrialRules");
  if (!Found || !Table)
    reportFatalUsageError(Twine(Path) + " is no library from `vb trial-rules`");
  if (StringRef(Found) != Fingerprint)
    reportFatalUsageError(
        Twine(Path) +
        " is for another ISA, version or build of this compiler. Make it again "
        "with `vb trial-rules`, which says whether LLVM must be built first");
  return *static_cast<const RuleTable *>(Table);
}

/// The library is loaded when something first needs it.
const RuleTable &loadedRules() {
  static const RuleTable &Table = loadRules();
  return Table;
}

/// One array of the library.
template <auto Member> struct LoadedArray {
  static auto array() { return loadedRules().*Member; }
  auto begin() const { return array().begin(); }
  auto end() const { return array().end(); }
  size_t size() const { return array().size(); }
  decltype(auto) operator[](size_t Index) const { return array()[Index]; }
};

/// One answer about all rules of the library.
template <bool RuleTable::*Member> struct LoadedAnswer {
  operator bool() const { return loadedRules().*Member; }
};

constexpr LoadedArray<&RuleTable::OperationInfo> OperationInfo{};
constexpr LoadedArray<&RuleTable::Opcodes> Opcodes{};
constexpr LoadedArray<&RuleTable::Rules> Rules{};
constexpr LoadedArray<&RuleTable::RulesByOperation> RulesByOperation{};
constexpr LoadedAnswer<&RuleTable::AdditionsChangeNothingElse>
    AdditionsChangeNothingElse{};
constexpr LoadedArray<&RuleTable::Combines> Combines{};
constexpr LoadedArray<&RuleTable::CombinesByOperation> CombinesByOperation{};
