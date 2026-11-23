#ifndef SOFTSIM_UIM_FRONT_H
#define SOFTSIM_UIM_FRONT_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* L2 front-end contract: adapts the platform UIM Remote transport
 * (Qualcomm AIDL / Qualcomm HIDL / MTK) to the L3 control loop.
 * Implementations live in frontends/ and never talk to a card backend
 * directly. */

typedef struct UimFront UimFront;

typedef int32_t (*UimFrontApduInd)(void *ctx, int32_t slot,
                                   const uint8_t *cmd, size_t cmd_len);
typedef int32_t (*UimFrontSendApdu)(void *ctx, int32_t slot, int32_t status,
                                    const uint8_t *rsp, size_t rsp_len);
typedef int32_t (*UimFrontSendEvent)(void *ctx, int32_t slot, int32_t event,
                                     int32_t err_code);

typedef struct UimFrontCallbacks {
    void *ctx;
    UimFrontApduInd on_apdu_indication;
    UimFrontSendApdu send_apdu;
    UimFrontSendEvent send_event;
} UimFrontCallbacks;

typedef enum {
    UIM_FRONT_QTI_AIDL = 0,
    UIM_FRONT_QTI_HIDL = 1,
    UIM_FRONT_MTK = 2,
} UimFrontKind;

/* Returns 0 on success. The concrete front-end is chosen at startup by
 * core/control; backend selection is orthogonal to this choice. */
int32_t uim_front_create(UimFrontKind kind, const UimFrontCallbacks *callbacks,
                         UimFront **out);
int32_t uim_front_start(UimFront *front);
int32_t uim_front_stop(UimFront *front);
void uim_front_destroy(UimFront *front);

#ifdef __cplusplus
}
#endif

#endif
