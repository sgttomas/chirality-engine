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
#define REAL_OPEN open
#define REAL_OPENAT openat
#else
static int (*real_open)(const char *, int, ...);
static int (*real_openat)(int, const char *, int, ...);
#define REAL_OPEN real_open
#define REAL_OPENAT real_openat
static void resolve(void) {
  if (!real_open) real_open = (int (*)(const char *, int, ...))dlsym(RTLD_NEXT, "open");
  if (!real_openat) real_openat = (int (*)(int, const char *, int, ...))dlsym(RTLD_NEXT, "openat");
}
#endif

static void directory(int dirfd, char *dir, size_t size) {
  dir[0] = 0;
  if (dirfd == AT_FDCWD) {
    if (!getcwd(dir, size)) dir[0] = 0;
    return;
  }
#ifdef __APPLE__
  if (fcntl(dirfd, F_GETPATH, dir) == -1) dir[0] = 0;
#else
  char link[64];
  snprintf(link, sizeof link, "/proc/self/fd/%d", dirfd);
  ssize_t n = readlink(link, dir, size - 1);
  dir[n > 0 ? n : 0] = 0;
#endif
}

static void note(int dirfd, const char *path, int flags) {
  const char *log = getenv("CHIRALITY_OPENS");
  if (!log || !path) return;
  char full[PATH_MAX * 2];
  if (path[0] == '/') {
    snprintf(full, sizeof full, "%s", path);
  } else {
    char dir[PATH_MAX];
    directory(dirfd, dir, sizeof dir);
    snprintf(full, sizeof full, "%s/%s", dir, path);
  }
  char line[PATH_MAX * 2 + 64];
  int n = snprintf(line, sizeof line, "%d\t%d\t%s\n", (int)getpid(), flags, full);
  int fd = REAL_OPEN(log, O_WRONLY | O_APPEND | O_CREAT | O_CLOEXEC, 0600);
  if (fd >= 0) {
    ssize_t written = write(fd, line, n > (int)sizeof line ? (int)sizeof line : n);
    (void)written;
    close(fd);
  }
}

static mode_t mode_of(int flags, va_list ap) {
  return (flags & O_CREAT) ? (mode_t)va_arg(ap, int) : 0;
}

int chirality_open(const char *path, int flags, ...) {
  va_list ap;
  va_start(ap, flags);
  mode_t mode = mode_of(flags, ap);
  va_end(ap);
#ifndef __APPLE__
  resolve();
#endif
  int fd = REAL_OPEN(path, flags, mode);
  int saved = errno;
  note(AT_FDCWD, path, flags);
  errno = saved;
  return fd;
}

int chirality_openat(int dirfd, const char *path, int flags, ...) {
  va_list ap;
  va_start(ap, flags);
  mode_t mode = mode_of(flags, ap);
  va_end(ap);
#ifndef __APPLE__
  resolve();
#endif
  int fd = REAL_OPENAT(dirfd, path, flags, mode);
  int saved = errno;
  note(dirfd, path, flags);
  errno = saved;
  return fd;
}

#ifdef __APPLE__
__attribute__((used)) static struct { const void *replacement; const void *replacee; } interposed[] __attribute__((section("__DATA,__interpose"))) = {
  {(const void *)(unsigned long)&chirality_open, (const void *)(unsigned long)&open},
  {(const void *)(unsigned long)&chirality_openat, (const void *)(unsigned long)&openat},
};
#else
int open(const char *path, int flags, ...) __attribute__((alias("chirality_open")));
int open64(const char *path, int flags, ...) __attribute__((alias("chirality_open")));
int openat(int dirfd, const char *path, int flags, ...) __attribute__((alias("chirality_openat")));
int openat64(int dirfd, const char *path, int flags, ...) __attribute__((alias("chirality_openat")));
#endif
