#ifndef SOFTSIM_H
#define SOFTSIM_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct SoftSimSession SoftSimSession;
typedef struct SoftSimProfile SoftSimProfile;

typedef int32_t (*SoftSimAuthCallback)(
    void *ctx,
    const uint8_t *rand,
    size_t rand_len,
    const uint8_t *autn,
    size_t autn_len,
    uint8_t csim,
    uint8_t *out,
    size_t out_cap,
    size_t *out_len);

typedef struct SoftSimAuthCallbacks {
    void *ctx;
    SoftSimAuthCallback authenticate;
} SoftSimAuthCallbacks;

enum {
    SOFTSIM_OK = 0,
    SOFTSIM_ERR_NULL = -1,
    SOFTSIM_ERR_BAD_LEN = -2,
    SOFTSIM_ERR_BUFFER_TOO_SMALL = -3,
    SOFTSIM_ERR_INTERNAL = -4,
    SOFTSIM_ERR_PANIC = -5,
};

int32_t softsim_session_create(SoftSimSession **out);
int32_t softsim_session_create_with_callbacks(
    const SoftSimAuthCallbacks *callbacks,
    SoftSimSession **out);
int32_t softsim_session_create_with_milenage(
    const uint8_t *k,
    const uint8_t *opc,
    const uint8_t *sqn,
    SoftSimSession **out);
int32_t softsim_session_create_with_atr(
    const uint8_t *k,
    const uint8_t *opc,
    const uint8_t *sqn,
    const uint8_t *atr,
    int32_t atr_len,
    SoftSimSession **out);
/* Runtime eSIM profile: credentials + EF overrides supplied after build time.
 * The generated golden filesystem tree supplies the structure/FCP templates. */
int32_t softsim_profile_create(SoftSimProfile **out);
void softsim_profile_destroy(SoftSimProfile *profile);
int32_t softsim_profile_set_key(SoftSimProfile *profile, const uint8_t *data, size_t len);
int32_t softsim_profile_set_opc(SoftSimProfile *profile, const uint8_t *data, size_t len);
int32_t softsim_profile_set_imsi(SoftSimProfile *profile, const uint8_t *data, size_t len);
int32_t softsim_profile_set_iccid(SoftSimProfile *profile, const uint8_t *data, size_t len);
int32_t softsim_profile_set_atr(SoftSimProfile *profile, const uint8_t *data, size_t len);
int32_t softsim_profile_add_ef(
    SoftSimProfile *profile,
    uint16_t fid,
    const uint8_t *data,
    size_t len);
int32_t softsim_profile_add_record(
    SoftSimProfile *profile,
    uint16_t fid,
    uint8_t record,
    const uint8_t *data,
    size_t len);
size_t softsim_profile_skipped_count(const SoftSimProfile *profile);
uint16_t softsim_profile_skipped(const SoftSimProfile *profile, size_t index);
int32_t softsim_session_create_with_profile(SoftSimProfile *profile, SoftSimSession **out);
int32_t softsim_session_create_with_esim_manifest(
    const uint8_t *json,
    size_t len,
    SoftSimSession **out);

int32_t softsim_session_reset(SoftSimSession *session);
int32_t softsim_apdu_transmit(
    SoftSimSession *session,
    const uint8_t *cmd,
    size_t cmd_len,
    uint8_t *out,
    size_t out_cap,
    size_t *out_len);
int32_t softsim_session_destroy(SoftSimSession *session);

enum {
    SOFTSIM_UIM_SLOT_0 = 0,
    SOFTSIM_UIM_SLOT_1 = 1,
    SOFTSIM_UIM_APDU_STATUS_OK = 0,
    SOFTSIM_UIM_EVENT_CONN_UNAVAILABLE = 0,
    SOFTSIM_UIM_EVENT_CONN_AVAILABLE = 1,
    SOFTSIM_UIM_EVENT_CARD_INSERTED = 2,
    SOFTSIM_UIM_EVENT_CARD_REMOVED = 3,
    SOFTSIM_UIM_EVENT_CARD_ERROR = 4,
    SOFTSIM_UIM_EVENT_CARD_RESET = 5,
    SOFTSIM_UIM_EVENT_CARD_WAKEUP = 6,
};

typedef struct SoftSimUimRemoteEvent {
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
} SoftSimUimRemoteEvent;

typedef int32_t (*SoftSimApduResponseCallback)(
    void *ctx,
    int32_t slot,
    int32_t status,
    const uint8_t *data,
    size_t data_len);

typedef int32_t (*SoftSimEventCallback)(
    void *ctx,
    const SoftSimUimRemoteEvent *event);

typedef struct SoftSimUimRemoteCallbacks {
    void *ctx;
    SoftSimApduResponseCallback send_apdu;
    SoftSimEventCallback send_event;
} SoftSimUimRemoteCallbacks;

int32_t softsim_uim_remote_set_transport(
    SoftSimSession *session,
    const SoftSimUimRemoteCallbacks *callbacks);
int32_t softsim_uim_remote_on_apdu_indication(
    SoftSimSession *session,
    int32_t slot,
    const uint8_t *cmd,
    size_t cmd_len);
int32_t softsim_uim_remote_send_event(
    SoftSimSession *session,
    const SoftSimUimRemoteEvent *event);

#ifdef __cplusplus
}
#endif

#endif
