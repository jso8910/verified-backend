#define _GNU_SOURCE
#include <linux/perf_event.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <string.h>
#include <stdio.h>
#include <unistd.h>
int main(int c, char **v) {
  struct perf_event_attr a; memset(&a, 0, sizeof a);
  a.type = PERF_TYPE_HARDWARE; a.size = sizeof a; a.config = PERF_COUNT_HW_INSTRUCTIONS;
  a.disabled = 1; a.inherit = 1; a.exclude_kernel = 1; a.exclude_hv = 1; a.enable_on_exec = 1;
  int fd = syscall(SYS_perf_event_open, &a, 0, -1, -1, 0);
  if (fd < 0) { perror("perf"); return 1; }
  pid_t p = fork();
  if (!p) { execv(v[1], v + 1); _exit(127); }
  int s; waitpid(p, &s, 0); long long n = 0; read(fd, &n, 8); fprintf(stdout, "%lld\n", n); return s != 0;
}
