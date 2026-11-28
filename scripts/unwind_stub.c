#include <stdint.h>

__attribute__((weak, visibility("hidden")))
int _Unwind_Backtrace(void *trace, void *trace_argument) {
    (void)trace;
    (void)trace_argument;
    return 0;
}

__attribute__((weak, visibility("hidden")))
uintptr_t _Unwind_GetIP(void *context) {
    (void)context;
    return 0;
}

__attribute__((weak, visibility("hidden")))
uintptr_t _Unwind_GetIPInfo(void *context, int *ip_before_insn) {
    (void)context;
    if (ip_before_insn) {
        *ip_before_insn = 0;
    }
    return 0;
}

__attribute__((weak, visibility("hidden")))
void *_Unwind_GetLanguageSpecificData(void *context) {
    (void)context;
    return 0;
}

__attribute__((weak, visibility("hidden")))
uintptr_t _Unwind_GetRegionStart(void *context) {
    (void)context;
    return 0;
}

__attribute__((weak, visibility("hidden")))
uintptr_t _Unwind_GetTextRelBase(void *context) {
    (void)context;
    return 0;
}

__attribute__((weak, visibility("hidden")))
uintptr_t _Unwind_GetDataRelBase(void *context) {
    (void)context;
    return 0;
}

__attribute__((weak, visibility("hidden")))
void _Unwind_SetGR(void *context, int index, uintptr_t new_value) {
    (void)context;
    (void)index;
    (void)new_value;
}

__attribute__((weak, visibility("hidden")))
void _Unwind_SetIP(void *context, uintptr_t new_value) {
    (void)context;
    (void)new_value;
}

__attribute__((weak, visibility("hidden")))
void *_Unwind_FindEnclosingFunction(void *pc) {
    (void)pc;
    return 0;
}

__attribute__((weak, visibility("hidden")))
void _Unwind_Resume(void *exception_object) {
    (void)exception_object;
    __builtin_trap();
}

__attribute__((weak, visibility("hidden")))
void _Unwind_DeleteException(void *exception_object) {
    (void)exception_object;
}

__attribute__((weak, visibility("hidden")))
int _Unwind_RaiseException(void *exception_object) {
    (void)exception_object;
    return 5;
}
