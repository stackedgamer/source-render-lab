// LD_PRELOAD helper for profiling: lets any of this user's processes attach a
// debugger to this one process (yama ptrace_scope 1 otherwise only allows parents).
#include <sys/prctl.h>
__attribute__((constructor)) static void allow_ptrace(void) { prctl(PR_SET_PTRACER, PR_SET_PTRACER_ANY, 0, 0, 0); }
