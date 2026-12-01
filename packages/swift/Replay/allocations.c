#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>

static _Thread_local bool enabled;
static _Thread_local uint64_t calls, requested;

static void record(const void *result, size_t size) {
    if (enabled && result != NULL) {
        ++calls;
        requested += size;
    }
}

void gsx_profile_allocations_begin(void) {
    calls = 0;
    requested = 0;
    enabled = true;
}

void gsx_profile_allocations_read(uint64_t *result) {
    enabled = false;
    result[0] = calls;
    result[1] = requested;
}

static void *probe_malloc(size_t size) {
    void *result = malloc(size);
    record(result, size);
    return result;
}

static void *probe_calloc(size_t count, size_t size) {
    void *result = calloc(count, size);
    record(result, count * size);
    return result;
}

static void *probe_realloc(void *pointer, size_t size) {
    void *result = realloc(pointer, size);
    record(result, size);
    return result;
}

static int probe_posix_memalign(void **pointer, size_t alignment, size_t size) {
    int status = posix_memalign(pointer, alignment, size);
    if (status == 0) record(*pointer, size);
    return status;
}

static void *probe_aligned_alloc(size_t alignment, size_t size) {
    void *result = aligned_alloc(alignment, size);
    record(result, size);
    return result;
}

__attribute__((used, section("__DATA,__interpose")))
static const struct { const void *replacement; const void *original; } probes[] = {
    {probe_malloc, malloc}, {probe_calloc, calloc}, {probe_realloc, realloc},
    {probe_posix_memalign, posix_memalign}, {probe_aligned_alloc, aligned_alloc},
};
