#ifndef SOFTSIM_HOST_API_H
#define SOFTSIM_HOST_API_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* L4 host contract: implemented by hosts/zygisk (root companion).
 * Keeps privileged operations out of core/control, frontends and backends. */

typedef struct HostApi HostApi;

const HostApi *host_api_instance(void);

int32_t host_set_property(const char *key, const char *value);
int32_t host_get_property(const char *key, char *out, size_t out_cap);
int32_t host_start_process(const char *command);
int32_t host_bind_service(const char *instance);

/* Bound service handles are opaque to callers. */
typedef struct HostBinder HostBinder;
int32_t host_acquire_binder(const char *instance, HostBinder **out);
void host_release_binder(HostBinder *binder);

#ifdef __cplusplus
}
#endif

#endif
