#ifndef SOFTSIM_CONTROL_H
#define SOFTSIM_CONTROL_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* L3 control plane contract. Implemented by core/softsim/crates/softsim-control.
 *
 * Division of responsibility:
 *   - C++ front-ends (AIDL/HIDL/MTK) register callbacks via control_set_front()
 *     and forward APDU indications with control_on_apdu_indication().
 *   - C++ backends (softsim-core C ABI, bridge) register via
 *     control_set_backend(); they never receive binder callbacks directly.
 *   - C++ hosts (Zygisk companion) register privileged operations via
 *     control_set_host(). core/control never runs root commands itself.
 *
 * All callbacks must remain valid until the corresponding control_*_destroy()
 * or process exit. Callbacks may be invoked from the caller thread or the
 * periodic control_tick() thread, so they must be thread-safe.
 */

typedef struct Control Control;

/* Error codes (keep in sync with crates/softsim-control/src/error.rs). */
enum {
    CONTROL_OK = 0,
    CONTROL_ERR_NULL = -1,
    CONTROL_ERR_BAD_ARG = -2,
    CONTROL_ERR_NO_FRONT = -3,
    CONTROL_ERR_NO_BACKEND = -4,
    CONTROL_ERR_NO_HOST = -5,
    CONTROL_ERR_STATE = -6,
    CONTROL_ERR_CALLBACK = -7,
    CONTROL_ERR_BUFFER_TOO_SMALL = -8,
    CONTROL_ERR_INTERNAL = -9,
    CONTROL_ERR_PANIC = -10,
};

/* Front kinds: 0=QTI_AIDL, 1=QTI_HIDL, 2=MTK. */
/* Backend kinds: 0=softsim, 1=bridge, 2=esim. */
typedef struct ControlConfig {
    int32_t slot;
    int32_t front_kind;
    int32_t backend_kind;
    const uint8_t *atr;
    size_t atr_len;
    uint64_t apdu_idle_timeout_ms;
    uint64_t retry_gap_ms;
    uint32_t max_retries;
    uint64_t card_reset_delay_ms;
    const char *vsim_mode_property;
} ControlConfig;

/* Mirrors SoftSimUimRemoteEvent from card_backend.h. */
typedef struct ControlEvent {
    int32_t slot;
    int32_t event;
    const uint8_t *data;
    size_t data_len;
    int32_t err_code;
    int32_t transport;
    uint8_t has_transport;
    int32_t usage;
    uint8_t has_usage;
    int32_t apdu_timeout;
    uint8_t has_apdu_timeout;
    int32_t disable_all_polling;
    uint8_t has_disable_all_polling;
    int32_t poll_timer;
    uint8_t has_poll_timer;
} ControlEvent;

typedef int32_t (*ControlSendApdu)(void *ctx, int32_t slot, int32_t status,
                                   const uint8_t *rsp, size_t rsp_len);
typedef int32_t (*ControlSendEvent)(void *ctx, const ControlEvent *event);
typedef uint8_t (*ControlHasIndication)(void *ctx);
typedef uint8_t (*ControlRadioReady)(void *ctx);

typedef struct ControlFrontCallbacks {
    void *ctx;
    int32_t kind;
    ControlSendApdu send_apdu;
    ControlSendEvent send_event;
    ControlHasIndication has_seen_indication;  /* optional */
    ControlRadioReady radio_ready;             /* optional */
} ControlFrontCallbacks;

typedef int32_t (*ControlBackendAtr)(void *ctx, uint8_t *out, size_t cap, size_t *out_len);
typedef int32_t (*ControlBackendReset)(void *ctx);
typedef int32_t (*ControlBackendTransmit)(void *ctx, const uint8_t *cmd, size_t cmd_len,
                                          uint8_t *out, size_t cap, size_t *out_len);

typedef struct ControlBackendCallbacks {
    void *ctx;
    int32_t kind;
    ControlBackendAtr atr;          /* optional */
    ControlBackendReset reset;      /* optional */
    ControlBackendTransmit transmit;
} ControlBackendCallbacks;

typedef int32_t (*ControlSetProperty)(void *ctx, const char *key, const char *value);
typedef int32_t (*ControlGetProperty)(void *ctx, const char *key, char *out, size_t cap);
typedef int32_t (*ControlStartProcess)(void *ctx, const char *command);

typedef struct ControlHostCallbacks {
    void *ctx;
    ControlSetProperty set_property;
    ControlGetProperty get_property;
    ControlStartProcess start_process;
} ControlHostCallbacks;

/* Fill cfg with defaults (ATR pointer is static storage, do not free). */
int32_t control_config_default(ControlConfig *cfg);

int32_t control_create(const ControlConfig *cfg, Control **out);
int32_t control_set_front(Control *handle, const ControlFrontCallbacks *callbacks);
int32_t control_set_backend(Control *handle, const ControlBackendCallbacks *callbacks);
int32_t control_set_host(Control *handle, const ControlHostCallbacks *callbacks);

/* Emit CONN_AVAILABLE, schedule CARD_RESET after card_reset_delay_ms. */
int32_t control_start(Control *handle);
int32_t control_stop(Control *handle);

/* Called by the front-end when the modem sends an APDU. */
int32_t control_on_apdu_indication(Control *handle, int32_t slot,
                                   const uint8_t *cmd, size_t cmd_len);
/* Called by the backend when a remote card link comes back. */
int32_t control_on_link_reconnected(Control *handle, int32_t slot);
/* Called by the host when radio state changes (0 = down). */
int32_t control_on_radio_state(Control *handle, int32_t slot, int32_t state);

/* Periodic maintenance: call about once per second. */
int32_t control_tick(Control *handle);

/* Privileged operations, routed through the registered host callbacks. */
int32_t control_apply_policy(Control *handle);
int32_t control_set_vsim_mode(Control *handle, int32_t mode);

/* Write JSON + NUL into out. Returns required byte count (excluding NUL),
 * or CONTROL_ERR_BUFFER_TOO_SMALL; out_len (if non-null) is always filled. */
int32_t control_status_json(Control *handle, char *out, size_t cap, size_t *out_len);

int32_t control_destroy(Control *handle);

#ifdef __cplusplus
}
#endif

#endif /* SOFTSIM_CONTROL_H */
