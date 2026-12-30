#!/usr/bin/env bash
VB_MEMORY=4G /home/jason/Research/verified-backend/target/agent-tasks/outside.sh cargo build -j 3 -p sim --example trial "$@" 2>&1
