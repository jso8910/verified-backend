set -u; export VB_TRIAL_STEPS=$PWD/steps.txt
run() { rm -f steps.txt; scripts/trial-last-resort.sh rv32im rules/rv32im/stage4-rv32im.opus-2 old new 2>&1 | grep "^|\|does not\|rror" | cut -c1-200; python3 -I scripts/trial-steps.py steps.txt; }
echo "== once"; run
echo "== twice"; export VB_TRIAL_TWICE=1; run
