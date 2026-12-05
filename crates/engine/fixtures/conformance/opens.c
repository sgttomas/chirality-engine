#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#ifdef __APPLE__
extern int open_nocancel(const char *, int, ...) __asm("_open$NOCANCEL");
extern int openat_nocancel(int, const char *, int, ...) __asm("_openat$NOCANCEL");
extern FILE *fopen_extsn(const char *, const char *) __asm("_fopen$DARWIN_EXTSN");
#define REAL_OPEN open
#define REAL_OPENAT openat
#define REAL_FOPEN fopen
#else
static int (*real_open)(const char *, int, ...);
static int (*real_openat)(int, const char *, int, ...);
static FILE *(*real_fopen)(const char *, const char *);
#define REAL_OPEN real_open
#define REAL_OPENAT real_openat
#define REAL_FOPEN real_fopen
static void resolve(void) {
  if (!real_open) real_open = (int (*)(const char *, int, ...))dlsym(RTLD_NEXT, "open");
  if (!real_openat) real_openat = (int (*)(int, const char *, int, ...))dlsym(RTLD_NEXT, "openat");
  if (!real_fopen) real_fopen = (FILE * (*)(const char *, const char *)) dlsym(RTLD_NEXT, "fopen");
}
#endif

static int path_of(int fd, char *out, size_t size) {
  out[0] = 0;
#ifdef __APPLE__
  if (fcntl(fd, F_GETPATH, out) == -1) out[0] = 0;
#else
  char link[64];
  snprintf(link, sizeof link, "/proc/self/fd/%d", fd);
  ssize_t n = readlink(link, out, size - 1);
  out[n > 0 ? n : 0] = 0;
#endif
  return out[0] != 0;
}

static void directory(int dirfd, char *dir, size_t size) {
  dir[0] = 0;
  if (dirfd == AT_FDCWD) {
    if (!getcwd(dir, size)) dir[0] = 0;
    return;
  }
  path_of(dirfd, dir, size);
}

static void note(int dirfd, const char *path, int flags, int fd) {
  const char *log = getenv("CHIRALITY_OPENS");
  if (!log || !path) return;
  char full[PATH_MAX * 2];
  char opened[PATH_MAX];
  if (fd >= 0 && path_of(fd, opened, sizeof opened)) {
    snprintf(full, sizeof full, "%s", opened);
  } else if (path[0] == '/') {
    snprintf(full, sizeof full, "%s", path);
  } else {
    char dir[PATH_MAX];
    directory(dirfd, dir, sizeof dir);
    snprintf(full, sizeof full, "%s/%s", dir, path);
  }
  char line[PATH_MAX * 3];
  int n = snprintf(line, sizeof line, "%d\t%d\t%s\t%s\n", (int)getpid(), flags, full, path);
  if (n < 0) return;
  if ((size_t)n >= sizeof line) n = (int)sizeof line - 1;
  int out = REAL_OPEN(log, O_WRONLY | O_APPEND | O_CREAT | O_CLOEXEC, 0600);
  if (out >= 0) {
    ssize_t written = write(out, line, (size_t)n);
    (void)written;
    close(out);
  }
}

static mode_t mode_of(int flags, va_list ap) {
  return (flags & O_CREAT) ? (mode_t)va_arg(ap, int) : 0;
}

#define NOTED(call, dirfd, path, flags) \
  int fd = (call);                      \
  int saved = errno;                    \
  note(dirfd, path, flags, fd);         \
  errno = saved;                        \
  return fd;

int chirality_open(const char *path, int flags, ...) {
  va_list ap;
  va_start(ap, flags);
  mode_t mode = mode_of(flags, ap);
  va_end(ap);
#ifndef __APPLE__
  resolve();
#endif
  NOTED(REAL_OPEN(path, flags, mode), AT_FDCWD, path, flags)
}

int chirality_openat(int dirfd, const char *path, int flags, ...) {
  va_list ap;
  va_start(ap, flags);
  mode_t mode = mode_of(flags, ap);
  va_end(ap);
#ifndef __APPLE__
  resolve();
#endif
  NOTED(REAL_OPENAT(dirfd, path, flags, mode), dirfd, path, flags)
}

FILE *chirality_fopen(const char *path, const char *how) {
#ifndef __APPLE__
  resolve();
#endif
  FILE *file = REAL_FOPEN(path, how);
  int saved = errno;
  note(AT_FDCWD, path, -1, file ? fileno(file) : -1);
  errno = saved;
  return file;
}

#ifdef __APPLE__
int chirality_open_nocancel(const char *path, int flags, ...) {
  va_list ap;
  va_start(ap, flags);
  mode_t mode = mode_of(flags, ap);
  va_end(ap);
  NOTED(open_nocancel(path, flags, mode), AT_FDCWD, path, flags)
}

int chirality_openat_nocancel(int dirfd, const char *path, int flags, ...) {
  va_list ap;
  va_start(ap, flags);
  mode_t mode = mode_of(flags, ap);
  va_end(ap);
  NOTED(openat_nocancel(dirfd, path, flags, mode), dirfd, path, flags)
}

FILE *chirality_fopen_extsn(const char *path, const char *how) {
  FILE *file = fopen_extsn(path, how);
  int saved = errno;
  note(AT_FDCWD, path, -1, file ? fileno(file) : -1);
  errno = saved;
  return file;
}

__attribute__((used)) static struct { const void *replacement; const void *replacee; } interposed[] __attribute__((section("__DATA,__interpose"))) = {
  {(const void *)(unsigned long)&chirality_open, (const void *)(unsigned long)&open},
  {(const void *)(unsigned long)&chirality_openat, (const void *)(unsigned long)&openat},
  {(const void *)(unsigned long)&chirality_open_nocancel, (const void *)(unsigned long)&open_nocancel},
  {(const void *)(unsigned long)&chirality_openat_nocancel, (const void *)(unsigned long)&openat_nocancel},
  {(const void *)(unsigned long)&chirality_fopen, (const void *)(unsigned long)&fopen},
  {(const void *)(unsigned long)&chirality_fopen_extsn, (const void *)(unsigned long)&fopen_extsn},
};
#else
int open(const char *path, int flags, ...) __attribute__((alias("chirality_open")));
int open64(const char *path, int flags, ...) __attribute__((alias("chirality_open")));
int openat(int dirfd, const char *path, int flags, ...) __attribute__((alias("chirality_openat")));
int openat64(int dirfd, const char *path, int flags, ...) __attribute__((alias("chirality_openat")));
FILE *fopen(const char *path, const char *how) __attribute__((alias("chirality_fopen")));
FILE *fopen64(const char *path, const char *how) __attribute__((alias("chirality_fopen")));
#endif
