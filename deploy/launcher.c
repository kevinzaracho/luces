// Lanzador fijo de Luces.app: arranca el server (argv[1]) como proceso hijo y espera.
//
// macOS recuerda el permiso de "Red local" por la firma de la app que lo pidió. Si la app
// fuera el server mismo, cada recompilación sería una app nueva y volvería a preguntar. Este
// lanzador no cambia nunca: la app queda siempre igual y el server (hijo suyo, sin firma
// propia que importe) hereda el permiso. Por eso no hace exec: tiene que seguir vivo.
//
// Le pasa SIGTERM/SIGINT/SIGHUP al server (launchd lo para con SIGTERM) y sale con su estado,
// así KeepAlive lo relanza si el server se cae.
#include <errno.h>
#include <signal.h>
#include <spawn.h>
#include <stdio.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

extern char **environ;
static pid_t child = 0;

static void forward(int sig) {
  if (child > 0) kill(child, sig);
}

int main(int argc, char *argv[]) {
  if (argc < 2) {
    fprintf(stderr, "uso: %s <server> [args...]\n", argv[0]);
    return 64;
  }
  struct sigaction sa;
  memset(&sa, 0, sizeof sa);
  sa.sa_handler = forward;
  sigaction(SIGTERM, &sa, NULL);
  sigaction(SIGINT, &sa, NULL);
  sigaction(SIGHUP, &sa, NULL);

  int err = posix_spawn(&child, argv[1], NULL, NULL, &argv[1], environ);
  if (err != 0) {
    fprintf(stderr, "[luces] no pude arrancar %s: %s\n", argv[1], strerror(err));
    return 1;
  }
  int status = 0;
  while (waitpid(child, &status, 0) < 0) {
    if (errno != EINTR) return 1;
  }
  if (WIFEXITED(status)) return WEXITSTATUS(status);
  if (WIFSIGNALED(status)) return 128 + WTERMSIG(status);
  return 1;
}
