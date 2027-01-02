/* Diagnostic only, for the `arenas` phase of retention.py. Preloaded into the
 * app, it replaces no allocator function: one thread waits on a FIFO and
 * writes malloc_info() when asked. What it needs is allocated before main, so
 * that the thread itself allocates nothing and gets no arena. */
#define _GNU_SOURCE
#include <fcntl.h>
#include <malloc.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

static FILE *out;
static int ask = -1, done = -1;
static char buffer[1 << 16];

static void *serve(void *unused) {
    char byte;
    (void)unused;
    while (read(ask, &byte, 1) == 1) {
        rewind(out);
        int bad = ftruncate(fileno(out), 0) != 0;
        bad |= malloc_info(0, out) != 0;
        bad |= fflush(out) != 0;
        byte = bad ? 'x' : '.';
        if (write(done, &byte, 1) != 1) break;
    }
    return NULL;
}

__attribute__((constructor)) static void begin(void) {
    const char *base = getenv("ARENAS");
    if (!base) return;
    char path[256];
    snprintf(path, sizeof path, "%s.ask", base);
    ask = open(path, O_RDWR | O_CLOEXEC);
    snprintf(path, sizeof path, "%s.done", base);
    done = open(path, O_RDWR | O_CLOEXEC);
    snprintf(path, sizeof path, "%s.xml", base);
    out = fopen(path, "we");
    /* No child of the app may answer in its place. */
    unsetenv("ARENAS");
    unsetenv("LD_PRELOAD");
    if (ask < 0 || done < 0 || !out) _exit(97);
    setvbuf(out, buffer, _IOFBF, sizeof buffer);
    sigset_t all, before;
    sigfillset(&all);
    pthread_sigmask(SIG_SETMASK, &all, &before);
    pthread_t thread;
    if (pthread_create(&thread, NULL, serve, NULL)) _exit(98);
    pthread_setname_np(thread, "arenas");
    pthread_sigmask(SIG_SETMASK, &before, NULL);
}
