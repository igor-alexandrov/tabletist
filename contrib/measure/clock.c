/* clock OUT command...: runs one command and prints, as JSON, how long it
 * took, when its first byte came, its CPU time, its peak memory and its exit.
 * Its stdout goes to OUT and its stderr to OUT.err.
 *
 * A small program of its own because Linux counts what a child held before
 * its exec in ru_maxrss: a command started by Python has Python's peak. */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1e3 + t.tv_nsec / 1e6;
}

static double ms(struct timeval t) { return t.tv_sec * 1e3 + t.tv_usec / 1e3; }

int main(int argc, char **argv) {
    static char part[1 << 16];
    char errors[4096];
    int ends[2], status;
    if (argc < 3) return 125;
    snprintf(errors, sizeof errors, "%s.err", argv[1]);
    int out = open(argv[1], O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0600);
    int err = open(errors, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0600);
    int null = open("/dev/null", O_RDONLY | O_CLOEXEC);
    if (out < 0 || err < 0 || null < 0 || pipe2(ends, O_CLOEXEC)) return 125;
    double start = now(), first = -1;
    pid_t child = fork();
    if (child < 0) return 125;
    if (child == 0) {
        if (dup2(null, 0) < 0 || dup2(ends[1], 1) < 0 || dup2(err, 2) < 0) _exit(126);
        execvp(argv[2], argv + 2);
        _exit(127);
    }
    close(ends[1]);
    long long bytes = 0;
    ssize_t got;
    while ((got = read(ends[0], part, sizeof part)) != 0) {
        if (got < 0 && errno == EINTR) continue;
        if (got < 0) return 125;
        if (first < 0) first = now() - start;
        bytes += got;
        if (write(out, part, got) != got) return 125;
    }
    struct rusage used;
    if (wait4(child, &status, 0, &used) != child) return 125;
    double took = now() - start;
    printf("{\"wall_ms\": %.4f, \"first_byte_ms\": ", took);
    if (first < 0) printf("null");
    else printf("%.4f", first);
    printf(", \"cpu_ms\": %.3f, \"peak_rss\": %ld, \"bytes\": %lld, \"exit\": %d}\n",
           ms(used.ru_utime) + ms(used.ru_stime), used.ru_maxrss * 1024, bytes,
           WIFEXITED(status) ? WEXITSTATUS(status) : 128 + WTERMSIG(status));
    return 0;
}
