// Trial only. Counts executed host instructions in user mode, like
// `perf stat -e instructions:u`, or samples them, like `perf record`.
//   icount COMMAND...                 prints the number to stderr
//   icount -t FILE COMMAND...         appends two numbers to FILE: all, and without
//                                     the processes that COMMAND starts
//   (as NAME, a link to icount)       runs /usr/bin/NAME, and appends its number to
//                                     the file that ICOUNT_LOG names
//   icount -s PERIOD FILE COMMAND...  writes one line "address file offset" per sample
// Hybrid processors have one counter for each kind of core, so both are added.
#define _GNU_SOURCE
#include <errno.h>
#include <linux/perf_event.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>
#define PAGES 64
static int type(const char *pmu) {
  char p[99]; snprintf(p, 99, "/sys/bus/event_source/devices/%s/type", pmu);
  FILE *f = fopen(p, "r"); int t = -1;
  if (f) { if (fscanf(f, "%d", &t) != 1) t = -1; fclose(f); }
  return t;
}
int main(int n, char **a) {
  uint64_t period = 0; FILE *out = 0; int c = 1;
  if (n > 1 && !strcmp(a[1], "-s")) { period = strtoull(a[2], 0, 0); out = fopen(a[3], "w"); c = 4; }
  int threads = 0; const char *self = strrchr(a[0], '/'); self = self ? self + 1 : a[0];
  static char real[256];
  if (strcmp(self, "icount")) { snprintf(real, 256, "/usr/bin/%s", self); a[0] = real; c = 0; out = fopen(getenv("ICOUNT_LOG"), "a"); }
  else if (!strcmp(a[1], "-t")) { threads = 1; out = fopen(a[2], "a"); c = 3; }
  int go[2]; if (pipe(go)) return 1;
  pid_t child = fork();
  if (!child) { char b; close(go[1]); if (read(go[0], &b, 1) != 1) _exit(1); execvp(a[c], a + c); perror(a[c]); _exit(127); }
  const char *pmus[2] = {"cpu_core", "cpu_atom"}; int fd[2], own[2] = {-1, -1}; char *ring[2] = {0};
  long page = sysconf(_SC_PAGESIZE);
  for (int i = 0; i < 2; i++) {
    struct perf_event_attr e = {0};
    e.size = sizeof e; e.type = PERF_TYPE_HARDWARE;
    e.config = ((uint64_t)type(pmus[i]) << 32) | PERF_COUNT_HW_INSTRUCTIONS;
    e.exclude_kernel = e.exclude_hv = 1; e.disabled = 1; e.enable_on_exec = 1;
    if (period) { e.sample_period = period; e.sample_type = PERF_SAMPLE_IP | PERF_SAMPLE_CALLCHAIN; e.exclude_callchain_kernel = 1; e.mmap = 1; e.mmap2 = 1; }
    else e.inherit = 1;
    fd[i] = syscall(SYS_perf_event_open, &e, child, -1, -1, 0);
    if (threads) { e.inherit_thread = 1; own[i] = syscall(SYS_perf_event_open, &e, child, -1, -1, 0); }
    if (fd[i] < 0 || (threads && own[i] < 0)) { perror("perf_event_open"); return 1; }
    if (period) { ring[i] = mmap(0, (1 + PAGES) * page, PROT_READ | PROT_WRITE, MAP_SHARED, fd[i], 0);
      if (ring[i] == MAP_FAILED) { perror("mmap"); return 1; } }
  }
  if (write(go[1], "x", 1) != 1) return 1;
  struct { uint64_t a, l, o; char f[256]; } m[256]; int maps = 0, status = 0, done = 0; uint64_t lost = 0;
  while (!done) {
    if (period) { usleep(20000); done = waitpid(child, &status, WNOHANG) == child; }
    else { waitpid(child, &status, 0); done = 1; }
    for (int i = 0; period && i < 2; i++) {
      struct perf_event_mmap_page *h = (void *)ring[i]; char *d = ring[i] + page; uint64_t z = PAGES * page;
      uint64_t head = __atomic_load_n(&h->data_head, __ATOMIC_ACQUIRE), t = h->data_tail;
      while (t < head) {
        char r[4096]; struct perf_event_header e;
        for (unsigned k = 0; k < sizeof e; k++) ((char *)&e)[k] = d[(t + k) % z];
        for (unsigned k = 0; k < e.size && k < sizeof r; k++) r[k] = d[(t + k) % z];
        if (e.type == PERF_RECORD_SAMPLE) {
          uint64_t depth = *(uint64_t *)(r + 16), *chain = (uint64_t *)(r + 24);
          for (uint64_t j = 0; j < depth && j < 24; j++) {
            uint64_t ip = chain[j], o = ip; const char *f = "?";
            if (ip > (uint64_t)-4096) continue; // Only marks what follows.
            if (j > 1) ip--; // The call, not the instruction after it.
            for (int k = 0; k < maps; k++) if (ip >= m[k].a && ip < m[k].a + m[k].l) { f = m[k].f; o = ip - m[k].a + m[k].o; }
            fprintf(out, "%#lx %s;", o, f);
          }
          fprintf(out, "\n");
        } else if (e.type == PERF_RECORD_MMAP2 && maps < 256) {
          m[maps].a = *(uint64_t *)(r + 16); m[maps].l = *(uint64_t *)(r + 24); m[maps].o = *(uint64_t *)(r + 32);
          snprintf(m[maps++].f, 256, "%s", r + 72);
        } else if (e.type == PERF_RECORD_LOST) lost += *(uint64_t *)(r + 16);
        t += e.size;
      }
      __atomic_store_n(&h->data_tail, t, __ATOMIC_RELEASE);
    }
  }
  uint64_t v[2] = {0}, sum = 0;
  for (int i = 0; i < 2; i++) if (read(fd[i], &v[i], 8) == 8) sum += v[i];
  if (threads) { uint64_t w, o = 0; for (int i = 0; i < 2; i++) if (read(own[i], &w, 8) == 8) o += w; fprintf(out, "%lu %lu\n", sum, o); }
  else if (c == 0) fprintf(out, "%s %lu\n", self, sum);
  else fprintf(stderr, "icount %lu (lost %lu)\n", sum, lost);
  return WIFEXITED(status) ? WEXITSTATUS(status) : 1;
}
