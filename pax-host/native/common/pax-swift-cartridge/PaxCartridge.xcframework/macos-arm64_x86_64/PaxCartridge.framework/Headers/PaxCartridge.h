// <PaxCartridge.h>
// Header to expose Rust data & logic via FFI -- if it isn't here, it doesn't exist to Swift.
//
// SEE ALSO: `pax-chassis-macos/src/lib.rs` where this logic is managed.

#include <stdarg.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include "PaxProgramExports.h"

typedef struct NativeMessageQueue {
    uint8_t *data_ptr;
    uint64_t length;
} NativeMessageQueue;

typedef struct InterruptBuffer {
    const void *data_ptr;
    uint64_t length;
} InterruptBuffer;

typedef struct PaxEngineContainer PaxEngineContainer;

struct PaxEngineContainer *pax_init(float initial_width, float initial_height) PAX_PROGRAM_EXPORT(pax_init);

// Optional designtime export. Connect only this guest to its development server.
bool pax_designtime_connect_local_server(struct PaxEngineContainer *container, const uint8_t *address, size_t length);

void pax_activate_application(struct PaxEngineContainer *container);

void pax_dealloc_engine(struct PaxEngineContainer * container);

bool pax_has_pending_properties(struct PaxEngineContainer *container);

void pax_set_shutdown_waker(uint64_t token, void (*wake)(uint64_t));
uint64_t pax_pump_shutdowns(void);
uint32_t pax_cartridge_abi_version(void) PAX_PROGRAM_EXPORT(pax_cartridge_abi_version);
size_t pax_cartridge_program_id(uint8_t *buffer, size_t capacity) PAX_PROGRAM_EXPORT(pax_cartridge_program_id);
void pax_shutdown_for_replacement(PaxEngineContainer *container);

void pax_set_property_waker(struct PaxEngineContainer *container, uint64_t token, void (*wake)(uint64_t));

// Cartridge ABI 3: root selection plus keyboard default-prevention results.
bool pax_interrupt(struct PaxEngineContainer *engine_container, const void * interrupt);

struct NativeMessageQueue *pax_tick(struct PaxEngineContainer *engine_container,
                                    void *cgContext,
                                    float width,
                                    float height,
                                    float dpr);

struct NativeMessageQueue *pax_get_layer_canvas_plan(struct PaxEngineContainer *engine_container,
                                                     uint32_t layer_id,
                                                     float dpr);

void pax_surface_registry_begin_frame(struct PaxEngineContainer *engine_container,
                                      uint32_t layer_count);

void pax_surface_registry_set_layer_active(struct PaxEngineContainer *engine_container,
                                           uint32_t layer_id,
                                           bool active);

void pax_surface_registry_register_surface(struct PaxEngineContainer *engine_container,
                                           uint32_t layer_id,
                                           const char *key_ptr,
                                           const char *host_signature_ptr,
                                           float origin_x,
                                           float origin_y,
                                           int32_t replay_priority,
                                           float logical_width,
                                           float logical_height,
                                           uint32_t surface_width,
                                           uint32_t surface_height,
                                           float dpr_x,
                                           float dpr_y,
                                           void *layer_ptr);

void pax_refresh_render_surfaces(struct PaxEngineContainer *engine_container);

void pax_render(struct PaxEngineContainer *engine_container);

struct NativeMessageQueue *pax_designtime_inspect_tree(struct PaxEngineContainer *engine_container,
                                                       int64_t max_depth);

// Optional in development cartridges. Resolve dynamically for older guests.
struct NativeMessageQueue *pax_designtime_scene(struct PaxEngineContainer *engine_container,
                                               const struct InterruptBuffer *request_buffer);

struct NativeMessageQueue *pax_designtime_ray_cast(struct PaxEngineContainer *engine_container,
                                                   const struct InterruptBuffer *request_buffer);

struct NativeMessageQueue *pax_designtime_selector_query(struct PaxEngineContainer *engine_container,
                                                         const struct InterruptBuffer *request_buffer);

struct NativeMessageQueue *pax_designtime_replace_node(struct PaxEngineContainer *engine_container,
                                                       const struct InterruptBuffer *request_buffer);

void pax_dealloc_message_queue(struct NativeMessageQueue *queue);

// Inputs are copied during the call. Reply bytes are borrowed for the callback.
PaxEngineContainer *pax_init_entry(float width, float height, const uint8_t *entry, size_t entry_len, const uint8_t *data, size_t len) PAX_PROGRAM_EXPORT(pax_init_entry);
PaxEngineContainer *pax_init_with_data(float width, float height, const uint8_t *data, size_t len) PAX_PROGRAM_EXPORT(pax_init_with_data);
void pax_cartridge_request(PaxEngineContainer *engine, const uint8_t *data, size_t len, void *context, void (*reply)(void *, uint32_t, const uint8_t *, size_t));
