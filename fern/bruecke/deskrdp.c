#include "deskrdp.h"

#include <stdlib.h>
#include <string.h>

#include <freerdp/channels/channels.h>
#include <freerdp/client.h>
#include <freerdp/client/channels.h>
#include <freerdp/client/cliprdr.h>
#include <freerdp/client/disp.h>
#include <freerdp/client/rdpgfx.h>
#include <freerdp/freerdp.h>
#include <freerdp/gdi/gdi.h>
#include <freerdp/gdi/gfx.h>
#include <freerdp/graphics.h>
#include <freerdp/input.h>
#include <freerdp/utils/signal.h>
#include <winpr/crt.h>
#include <winpr/input.h>
#include <winpr/string.h>
#include <winpr/user.h>
#include <winpr/winsock.h>
#include <winpr/wlog.h>
#include <winpr/synch.h>
#include <winpr/sysinfo.h>

typedef struct { uint8_t kind; uint16_t a, b, c; } action;
enum { ROOM = 512 };

typedef struct {
    rdpClientContext common;
    desk_rdp *owner;
} context_t;

struct desk_rdp {
    rdpContext *context;
    desk_rdp_events events;
    HANDLE wake;
    CRITICAL_SECTION lock;
    action queue[ROOM];
    unsigned head, count;
    bool stop, connected, refused;
    /// Seit der letzten neuen Größe kam ein Bild. Davor ist die Fläche von FreeRDP nur leer und weiß.
    bool seen;
    /// Verdeckt, was der PC davon weiß, und ob dazu noch etwas zu sagen ist.
    bool hidden, told, due;
    /// Seit wann die Anmeldung durch ist, 0 davor.
    uint64_t since;
    CliprdrClientContext *clip;
    char *text;
    bool offered, ready;
    DispClientContext *disp;
    bool sizable;
    uint32_t scale;
    uint16_t width, height;
};

typedef struct { rdpPointer base; BYTE *pixels; } pointer_t;

static void push(desk_rdp *rdp, action next);
static desk_rdp *of(rdpContext *context) { return ((context_t *)context)->owner; }

// MARK: Bild

static BOOL begin_paint(rdpContext *context) {
    HGDI_WND hwnd = context->gdi->primary->hdc->hwnd;
    if (hwnd && hwnd->invalid) { hwnd->invalid->null = TRUE; hwnd->ninvalid = 0; }
    return TRUE;
}

static BOOL end_paint(rdpContext *context) {
    rdpGdi *gdi = context->gdi;
    HGDI_WND hwnd = gdi->primary->hdc->hwnd;
    if (!hwnd || !hwnd->invalid || hwnd->invalid->null) return TRUE;
    INT32 x = hwnd->invalid->x, y = hwnd->invalid->y, right = x + hwnd->invalid->w, bottom = y + hwnd->invalid->h;
    if (x < 0) x = 0;
    if (y < 0) y = 0;
    if (right > gdi->width) right = gdi->width;
    if (bottom > gdi->height) bottom = gdi->height;
    if (right > x && bottom > y) {
        desk_rdp *rdp = of(context);
        rdp->seen = true;
        rdp->events.paint(rdp->events.owner, gdi->primary_buffer, gdi->stride, (uint32_t)x, (uint32_t)y, (uint32_t)(right - x), (uint32_t)(bottom - y));
    }
    return TRUE;
}

/// Der Bildkanal malt in einem anderen Faden, darum mit seiner Sperre.
static void rdp_paint_all(desk_rdp *rdp) {
    rdpGdi *gdi = rdp->context->gdi;
    rdp_update_lock(rdp->context->update);
    if (gdi->primary_buffer && rdp->seen) rdp->events.paint(rdp->events.owner, gdi->primary_buffer, gdi->stride, 0, 0, (uint32_t)gdi->width, (uint32_t)gdi->height);
    rdp_update_unlock(rdp->context->update);
}

static BOOL resize(rdpContext *context) {
    UINT32 w = freerdp_settings_get_uint32(context->settings, FreeRDP_DesktopWidth), h = freerdp_settings_get_uint32(context->settings, FreeRDP_DesktopHeight);
    if ((UINT32)context->gdi->width != w || (UINT32)context->gdi->height != h) of(context)->seen = false;
    if (!gdi_resize(context->gdi, w, h)) return FALSE;
    of(context)->events.size(of(context)->events.owner, w, h);
    return TRUE;
}

// MARK: Mauszeiger

static BOOL pointer_new(rdpContext *context, rdpPointer *pointer) {
    pointer_t *mine = (pointer_t *)pointer;
    mine->pixels = calloc((size_t)pointer->width * pointer->height, 4);
    return mine->pixels && freerdp_image_copy_from_pointer_data(mine->pixels, PIXEL_FORMAT_BGRA32, 0, 0, 0, pointer->width, pointer->height, pointer->xorMaskData, pointer->lengthXorMask,
                                                                pointer->andMaskData, pointer->lengthAndMask, pointer->xorBpp, &context->gdi->palette);
}
static void pointer_free(rdpContext *context, rdpPointer *pointer) { free(((pointer_t *)pointer)->pixels); ((pointer_t *)pointer)->pixels = NULL; }
static BOOL pointer_set(rdpContext *context, rdpPointer *pointer) {
    desk_rdp *rdp = of(context);
    if (((pointer_t *)pointer)->pixels) rdp->events.cursor(rdp->events.owner, ((pointer_t *)pointer)->pixels, pointer->width, pointer->height, pointer->xPos, pointer->yPos);
    return TRUE;
}
static BOOL pointer_none(rdpContext *context) { of(context)->events.cursor(of(context)->events.owner, NULL, 0, 0, 0, 0); return TRUE; }
static BOOL pointer_default(rdpContext *context) { of(context)->events.cursor(of(context)->events.owner, NULL, 1, 0, 0, 0); return TRUE; }
static BOOL pointer_move(rdpContext *context, UINT32 x, UINT32 y) { return TRUE; }

// MARK: Zwischenablage, nur Text

static UINT clip_announce(desk_rdp *rdp) {
    CLIPRDR_FORMAT format = { .formatId = CF_UNICODETEXT };
    CLIPRDR_FORMAT_LIST list = { .common = { .msgType = CB_FORMAT_LIST }, .numFormats = rdp->offered ? 1 : 0, .formats = &format };
    return rdp->clip->ClientFormatList(rdp->clip, &list);
}
static UINT clip_ready(CliprdrClientContext *clip, const CLIPRDR_MONITOR_READY *ready) {
    desk_rdp *rdp = clip->custom;
    CLIPRDR_GENERAL_CAPABILITY_SET general = { .capabilitySetType = CB_CAPSTYPE_GENERAL, .capabilitySetLength = CB_CAPSTYPE_GENERAL_LEN, .version = CB_CAPS_VERSION_2, .generalFlags = CB_USE_LONG_FORMAT_NAMES };
    CLIPRDR_CAPABILITIES all = { .cCapabilitiesSets = 1, .capabilitySets = (CLIPRDR_CAPABILITY_SET *)&general };
    UINT bad = clip->ClientCapabilities(clip, &all);
    rdp->ready = true;
    return bad ? bad : clip_announce(rdp);
}
static UINT clip_server_caps(CliprdrClientContext *clip, const CLIPRDR_CAPABILITIES *all) { return CHANNEL_RC_OK; }
static UINT clip_list_answer(CliprdrClientContext *clip, const CLIPRDR_FORMAT_LIST_RESPONSE *answer) { return CHANNEL_RC_OK; }
static UINT clip_list(CliprdrClientContext *clip, const CLIPRDR_FORMAT_LIST *list) {
    CLIPRDR_FORMAT_LIST_RESPONSE answer = { .common = { .msgType = CB_FORMAT_LIST_RESPONSE, .msgFlags = CB_RESPONSE_OK } };
    UINT bad = clip->ClientFormatListResponse(clip, &answer);
    if (bad) return bad;
    for (UINT32 i = 0; i < list->numFormats; i++) {
        if (list->formats[i].formatId != CF_UNICODETEXT) continue;
        CLIPRDR_FORMAT_DATA_REQUEST ask = { .common = { .msgType = CB_FORMAT_DATA_REQUEST }, .requestedFormatId = CF_UNICODETEXT };
        return clip->ClientFormatDataRequest(clip, &ask);
    }
    return CHANNEL_RC_OK;
}
static UINT clip_data(CliprdrClientContext *clip, const CLIPRDR_FORMAT_DATA_RESPONSE *answer) {
    desk_rdp *rdp = clip->custom;
    size_t units = answer->common.dataLen / 2;
    // Mehr als ein paar Megabyte Text kopiert niemand aus Versehen.
    if (!(answer->common.msgFlags & CB_RESPONSE_OK) || !answer->requestedFormatData || !units || units > 4 << 20) return CHANNEL_RC_OK;
    char *text = ConvertWCharNToUtf8Alloc((const WCHAR *)answer->requestedFormatData, units, NULL);
    if (text && *text) rdp->events.copied(rdp->events.owner, text);
    free(text);
    return CHANNEL_RC_OK;
}
static UINT clip_send(desk_rdp *rdp, const char *text) {
    size_t units = 0;
    WCHAR *wide = text ? ConvertUtf8ToWCharAlloc(text, &units) : NULL;
    CLIPRDR_FORMAT_DATA_RESPONSE answer = { .common = { .msgType = CB_FORMAT_DATA_RESPONSE, .msgFlags = wide ? CB_RESPONSE_OK : CB_RESPONSE_FAIL, .dataLen = wide ? (UINT32)((units + 1) * 2) : 0 }, .requestedFormatData = (const BYTE *)wide };
    UINT bad = rdp->clip->ClientFormatDataResponse(rdp->clip, &answer);
    free(wide);
    return bad;
}
static UINT clip_request(CliprdrClientContext *clip, const CLIPRDR_FORMAT_DATA_REQUEST *ask) {
    desk_rdp *rdp = clip->custom;
    if (ask->requestedFormatId != CF_UNICODETEXT) return clip_send(rdp, NULL);
    rdp->events.wanted(rdp->events.owner);
    return CHANNEL_RC_OK;
}
static void clip_on(desk_rdp *rdp, CliprdrClientContext *clip) {
    rdp->ready = false;
    clip->custom = rdp;
    clip->MonitorReady = clip_ready; clip->ServerCapabilities = clip_server_caps; clip->ServerFormatList = clip_list; clip->ServerFormatListResponse = clip_list_answer;
    clip->ServerFormatDataRequest = clip_request; clip->ServerFormatDataResponse = clip_data;
    rdp->clip = clip;
}

// MARK: Größe im Betrieb ändern

static uint32_t device_scale(uint32_t scale) { return scale >= 180 ? 180 : scale >= 140 ? 140 : 100; }
/// Erst wenn der PC sagt, dass er es kann. Bis dahin wartet der letzte Wunsch.
static UINT disp_caps(DispClientContext *disp, UINT32 monitors, UINT32 a, UINT32 b) {
    desk_rdp *rdp = disp->custom;
    push(rdp, (action){ 9, 0, 0, 0 });
    return CHANNEL_RC_OK;
}
static void disp_on(desk_rdp *rdp, DispClientContext *disp) {
    rdp->sizable = false;
    disp->custom = rdp;
    disp->DisplayControlCaps = disp_caps;
    rdp->disp = disp;
}
static void disp_send(desk_rdp *rdp) {
    if (!rdp->disp || !rdp->sizable || !rdp->width) return;
    DISPLAY_CONTROL_MONITOR_LAYOUT one = { .Flags = DISPLAY_CONTROL_MONITOR_PRIMARY, .Width = rdp->width, .Height = rdp->height, .PhysicalWidth = rdp->width / 10, .PhysicalHeight = rdp->height / 10,
                                           .DesktopScaleFactor = rdp->scale, .DeviceScaleFactor = device_scale(rdp->scale) };
    rdp->width = 0;
    if (rdp->disp->SendMonitorLayout(rdp->disp, 1, &one)) WLog_WARN("deskpulse", "Neue Größe nicht gesendet");
}

// MARK: Verbinden

static void channel_on(void *raw, const ChannelConnectedEventArgs *e) {
    rdpContext *context = raw;
    if (strcmp(e->name, RDPGFX_DVC_CHANNEL_NAME) == 0) gdi_graphics_pipeline_init(context->gdi, (RdpgfxClientContext *)e->pInterface);
    else if (strcmp(e->name, CLIPRDR_SVC_CHANNEL_NAME) == 0) clip_on(of(context), e->pInterface);
    else if (strcmp(e->name, DISP_DVC_CHANNEL_NAME) == 0) disp_on(of(context), e->pInterface);
    else freerdp_client_OnChannelConnectedEventHandler(raw, e);
}
static void channel_off(void *raw, const ChannelDisconnectedEventArgs *e) {
    rdpContext *context = raw;
    if (strcmp(e->name, RDPGFX_DVC_CHANNEL_NAME) == 0) gdi_graphics_pipeline_uninit(context->gdi, (RdpgfxClientContext *)e->pInterface);
    else if (strcmp(e->name, CLIPRDR_SVC_CHANNEL_NAME) == 0) { of(context)->ready = false; of(context)->clip = NULL; }
    else if (strcmp(e->name, DISP_DVC_CHANNEL_NAME) == 0) { of(context)->sizable = false; of(context)->disp = NULL; }
    else freerdp_client_OnChannelDisconnectedEventHandler(raw, e);
}

static BOOL pre_connect(freerdp *instance) {
    return PubSub_SubscribeChannelConnected(instance->context->pubSub, channel_on) >= 0 && PubSub_SubscribeChannelDisconnected(instance->context->pubSub, channel_off) >= 0;
}

static BOOL post_connect(freerdp *instance) {
    rdpContext *context = instance->context;
    if (!gdi_init(instance, PIXEL_FORMAT_BGRA32)) return FALSE;
    rdpPointer pointer = { 0 };
    pointer.size = sizeof(pointer_t);
    pointer.New = pointer_new; pointer.Free = pointer_free; pointer.Set = pointer_set;
    pointer.SetNull = pointer_none; pointer.SetDefault = pointer_default; pointer.SetPosition = pointer_move;
    graphics_register_pointer(context->graphics, &pointer);
    context->update->BeginPaint = begin_paint;
    context->update->EndPaint = end_paint;
    context->update->DesktopResize = resize;
    desk_rdp *rdp = of(context);
    rdp->connected = true;
    rdp->seen = false;
    rdp->events.size(rdp->events.owner, (uint32_t)context->gdi->width, (uint32_t)context->gdi->height);
    return TRUE;
}
static void post_disconnect(freerdp *instance) { gdi_free(instance); }

/// Ohne Rückfrage: Falsche Zugangsdaten sind ein Fehler, den die App selbst erklärt.
static BOOL authenticate(freerdp *instance, char **user, char **password, char **domain, rdp_auth_reason reason) { return FALSE; }

/// 2 heißt: nur für dieses Mal. Was dauerhaft gilt, merkt sich die App.
static DWORD verify(freerdp *instance, const char *host, UINT16 port, const char *name, const char *subject, const char *issuer, const char *fingerprint, DWORD flags) {
    desk_rdp *rdp = of(instance->context);
    if (rdp->events.trust(rdp->events.owner, fingerprint ? fingerprint : "")) return 2;
    rdp->refused = true;
    return 0;
}
static DWORD verify_changed(freerdp *instance, const char *host, UINT16 port, const char *name, const char *subject, const char *issuer, const char *fingerprint, const char *old_subject,
                            const char *old_issuer, const char *old_fingerprint, DWORD flags) { return verify(instance, host, port, name, subject, issuer, fingerprint, flags); }

static BOOL client_new(freerdp *instance, rdpContext *context) {
    instance->PreConnect = pre_connect;
    instance->PostConnect = post_connect;
    instance->PostDisconnect = post_disconnect;
    instance->AuthenticateEx = authenticate;
    instance->VerifyCertificateEx = verify;
    instance->VerifyChangedCertificateEx = verify_changed;
    return TRUE;
}
static void client_free(freerdp *instance, rdpContext *context) {}

static BOOL CALLBACK once_ready(PINIT_ONCE once, PVOID nothing, PVOID *none) {
    (void)once; (void)nothing; (void)none;
    WSADATA data;
    // In den Meldungen stehen Namen und Adressen. Lesen soll sie nur, wer einen Fehler sucht.
    if (!getenv("DESKPULSE_FERN_LOG")) WLog_SetLogLevel(WLog_GetRoot(), WLOG_OFF);
    return WSAStartup(MAKEWORD(2, 2), &data) == 0;
}

desk_rdp *desk_rdp_new(const desk_rdp_target *target, desk_rdp_events events) {
    static INIT_ONCE once = INIT_ONCE_STATIC_INIT;
    if (!InitOnceExecuteOnce(&once, once_ready, NULL, NULL)) return NULL;
    RDP_CLIENT_ENTRY_POINTS entry = { 0 };
    entry.Version = RDP_CLIENT_INTERFACE_VERSION;
    entry.Size = sizeof(RDP_CLIENT_ENTRY_POINTS_V1);
    entry.ContextSize = sizeof(context_t);
    entry.ClientNew = client_new;
    entry.ClientFree = client_free;
    rdpContext *context = freerdp_client_context_new(&entry);
    if (!context) return NULL;
    desk_rdp *rdp = calloc(1, sizeof(desk_rdp));
    if (!rdp) { freerdp_client_context_free(context); return NULL; }
    rdp->context = context;
    rdp->events = events;
    rdp->scale = target->scale;
    rdp->wake = CreateEventA(NULL, TRUE, FALSE, NULL);
    InitializeCriticalSection(&rdp->lock);
    ((context_t *)context)->owner = rdp;

    rdpSettings *s = context->settings;
    bool ok = freerdp_settings_set_string(s, FreeRDP_ConfigPath, target->folder)
        && freerdp_settings_set_string(s, FreeRDP_ServerHostname, target->host) && freerdp_settings_set_uint32(s, FreeRDP_ServerPort, target->port)
        && freerdp_settings_set_string(s, FreeRDP_Username, target->user) && freerdp_settings_set_string(s, FreeRDP_Domain, *target->domain ? target->domain : NULL)
        && freerdp_settings_set_string(s, FreeRDP_Password, target->password) && freerdp_settings_set_bool(s, FreeRDP_AutoLogonEnabled, TRUE)
        && freerdp_settings_set_uint32(s, FreeRDP_DesktopWidth, target->width & ~1u) && freerdp_settings_set_uint32(s, FreeRDP_DesktopHeight, target->height & ~1u)
        && freerdp_settings_set_uint32(s, FreeRDP_DesktopScaleFactor, target->scale) && freerdp_settings_set_uint32(s, FreeRDP_DeviceScaleFactor, device_scale(target->scale))
        && freerdp_settings_set_uint32(s, FreeRDP_ColorDepth, 32) && freerdp_settings_set_uint32(s, FreeRDP_KeyboardLayout, target->keyboard)
        // Nur mit Anmeldung vor dem Verbinden. Das alte, unsichere Verfahren bleibt aus.
        && freerdp_settings_set_bool(s, FreeRDP_NlaSecurity, TRUE) && freerdp_settings_set_bool(s, FreeRDP_TlsSecurity, FALSE) && freerdp_settings_set_bool(s, FreeRDP_RdpSecurity, FALSE)
        && freerdp_settings_set_bool(s, FreeRDP_UnicodeInput, TRUE) && freerdp_settings_set_bool(s, FreeRDP_AllowFontSmoothing, TRUE)
        && freerdp_settings_set_bool(s, FreeRDP_SupportGraphicsPipeline, TRUE) && freerdp_settings_set_bool(s, FreeRDP_GfxH264, TRUE)
        && freerdp_settings_set_bool(s, FreeRDP_GfxAVC444, TRUE) && freerdp_settings_set_bool(s, FreeRDP_GfxAVC444v2, TRUE)
        && freerdp_settings_set_bool(s, FreeRDP_NetworkAutoDetect, TRUE) && freerdp_settings_set_uint32(s, FreeRDP_ConnectionType, CONNECTION_TYPE_AUTODETECT)
        && freerdp_settings_set_bool(s, FreeRDP_AutoReconnectionEnabled, TRUE) && freerdp_settings_set_uint32(s, FreeRDP_AutoReconnectMaxRetries, 4)
        && freerdp_settings_set_bool(s, FreeRDP_AudioPlayback, target->sound == 0) && freerdp_settings_set_bool(s, FreeRDP_RemoteConsoleAudio, target->sound == 1)
        && freerdp_settings_set_bool(s, FreeRDP_RedirectClipboard, TRUE) && freerdp_settings_set_bool(s, FreeRDP_SupportDisplayControl, TRUE)
        && freerdp_settings_set_uint32(s, FreeRDP_TcpConnectTimeout, 8000);
    if (!ok || !rdp->wake) { desk_rdp_free(rdp); return NULL; }
    return rdp;
}

void desk_rdp_free(desk_rdp *rdp) {
    freerdp_client_context_free(rdp->context);
    if (rdp->wake) CloseHandle(rdp->wake);
    DeleteCriticalSection(&rdp->lock);
    free(rdp->text);
    memset(rdp, 0, sizeof *rdp);
    free(rdp);
}

// MARK: Eingaben

static void push(desk_rdp *rdp, action next) {
    EnterCriticalSection(&rdp->lock);
    // Mehrere Bewegungen hintereinander sind eine.
    action *last = rdp->count ? &rdp->queue[(rdp->head + rdp->count - 1) % ROOM] : NULL;
    if (last && last->kind == 1 && next.kind == 1 && last->a == PTR_FLAGS_MOVE && next.a == PTR_FLAGS_MOVE) *last = next;
    else if (rdp->count < ROOM) rdp->queue[(rdp->head + rdp->count++) % ROOM] = next;
    SetEvent(rdp->wake);
    LeaveCriticalSection(&rdp->lock);
}
void desk_rdp_mouse(desk_rdp *rdp, uint16_t flags, uint16_t x, uint16_t y) { push(rdp, (action){ 1, flags, x, y }); }
void desk_rdp_side(desk_rdp *rdp, uint16_t flags, uint16_t x, uint16_t y) { push(rdp, (action){ 11, flags, x, y }); }
void desk_rdp_key(desk_rdp *rdp, uint32_t key, bool down) {
    // Die Tabelle von FreeRDP kennt Umschalt, Strg und Alt nur mit Seite, und die erweiterten Tasten nur mit KBDEXT.
    switch (key) {
        case VK_SHIFT: key = VK_LSHIFT; break;
        case VK_CONTROL: key = VK_LCONTROL; break;
        case VK_MENU: key = VK_LMENU; break;
        case VK_LWIN: case VK_RWIN: case VK_APPS: case VK_INSERT: case VK_DELETE: case VK_HOME: case VK_END: case VK_PRIOR: case VK_NEXT:
        case VK_LEFT: case VK_RIGHT: case VK_UP: case VK_DOWN: key |= KBDEXT; break;
    }
    DWORD scan = GetVirtualScanCodeFromVirtualKeyCode(key, WINPR_KBD_TYPE_IBM_ENHANCED);
    if (scan) desk_rdp_scan(rdp, scan, down, false);
}
void desk_rdp_scan(desk_rdp *rdp, uint32_t scan, bool down, bool again) { push(rdp, (action){ 2, (uint16_t)scan, down, again }); }
void desk_rdp_sync(desk_rdp *rdp, uint16_t locks) { push(rdp, (action){ 4, locks, 0, 0 }); }
void desk_rdp_offer(desk_rdp *rdp) { push(rdp, (action){ 5, 0, 0, 0 }); }
void desk_rdp_clip(desk_rdp *rdp, const char *utf8) {
    EnterCriticalSection(&rdp->lock);
    free(rdp->text);
    rdp->text = utf8 ? _strdup(utf8) : NULL;
    LeaveCriticalSection(&rdp->lock);
    push(rdp, (action){ 6, 0, 0, 0 });
}
void desk_rdp_size(desk_rdp *rdp, uint32_t width, uint32_t height) { push(rdp, (action){ 7, (uint16_t)(width & ~1u), (uint16_t)height, 0 }); }
void desk_rdp_show(desk_rdp *rdp, bool on) { push(rdp, (action){ 8, on, 0, 0 }); }
void desk_rdp_refresh(desk_rdp *rdp) { push(rdp, (action){ 10, 0, 0, 0 }); }
void desk_rdp_char(desk_rdp *rdp, uint16_t c) { push(rdp, (action){ 3, c, 0, 0 }); }
void desk_rdp_stop(desk_rdp *rdp) {
    EnterCriticalSection(&rdp->lock);
    rdp->stop = true;
    SetEvent(rdp->wake);
    LeaveCriticalSection(&rdp->lock);
    freerdp_abort_connect_context(rdp->context);
}

/// Bittet um das ganze Bild und zeigt solange, was schon da ist. Ändert sich am PC nichts, schickt er sonst nichts.
static void refresh(desk_rdp *rdp) {
    rdpGdi *gdi = rdp->context->gdi;
    rdpUpdate *update = rdp->context->update;
    if (!gdi || !gdi->primary_buffer || gdi->width <= 0 || gdi->height <= 0) return;
    rdp_paint_all(rdp);
    RECTANGLE_16 all = { 0, 0, (UINT16)gdi->width, (UINT16)gdi->height };
    update->RefreshRect(rdp->context, 1, &all);
}
/// Bildpause und Nachfragen warten, bis die Verbindung eine Weile ruhig steht. Der PC meldet am Anfang und bei jeder neuen
/// Größe noch einmal neu an. Trifft ihn der Befehl genau dazwischen, legt er auf und das Bild bleibt schwarz.
enum { CALM = 1000 };
static void tend(desk_rdp *rdp) {
    rdpGdi *gdi = rdp->context->gdi;
    if (!rdp->due || !gdi || GetTickCount64() - rdp->since < CALM) return;
    rdp->due = false;
    // Von sich aus schickt der PC Bilder. Das muss man ihm nur sagen, wenn er vorher Pause hatte.
    // Absichtlich nicht über `gdi_send_suppress_output`: Das wirft auch Bilder weg, die noch unterwegs sind.
    if (rdp->hidden || rdp->told) {
        RECTANGLE_16 all = { 0, 0, (UINT16)gdi->width, (UINT16)gdi->height };
        rdp->context->update->SuppressOutput(rdp->context, !rdp->hidden, &all);
        rdp->told = rdp->hidden;
    }
    if (!rdp->hidden) refresh(rdp);
}

/// Nimmt nur das Wecken zurück, sonst dreht sich die Schleife im Leerlauf. Ein Ende bleibt gemeldet.
static void still(desk_rdp *rdp) {
    EnterCriticalSection(&rdp->lock);
    if (!rdp->stop) ResetEvent(rdp->wake);
    LeaveCriticalSection(&rdp->lock);
}

static void flush(desk_rdp *rdp) {
    rdpInput *input = rdp->context->input;
    for (;;) {
        EnterCriticalSection(&rdp->lock);
        if (!rdp->count) { ResetEvent(rdp->wake); LeaveCriticalSection(&rdp->lock); return; }
        action a = rdp->queue[rdp->head];
        rdp->head = (rdp->head + 1) % ROOM;
        rdp->count--;
        LeaveCriticalSection(&rdp->lock);
        switch (a.kind) {
            case 1: freerdp_input_send_mouse_event(input, a.a, a.b, a.c); break;
            case 11: freerdp_input_send_extended_mouse_event(input, a.a, a.b, a.c); break;
            case 2: freerdp_input_send_keyboard_event_ex(input, a.b, a.c, a.a); break;
            case 3: freerdp_input_send_unicode_keyboard_event(input, 0, a.a); freerdp_input_send_unicode_keyboard_event(input, KBD_FLAGS_RELEASE, a.a); break;
            case 4: freerdp_input_send_synchronize_event(input, a.a); break;
            case 5: rdp->offered = true; if (rdp->clip && rdp->ready) clip_announce(rdp); break;
            case 7: rdp->width = a.a; rdp->height = a.b; rdp->since = GetTickCount64(); disp_send(rdp); break;
            case 8: rdp->hidden = !a.a; rdp->due = true; break;
            case 10: rdp->due = true; break;
            case 9: rdp->sizable = true; disp_send(rdp); break;
            case 6: {
                EnterCriticalSection(&rdp->lock);
                char *text = rdp->text;
                rdp->text = NULL;
                LeaveCriticalSection(&rdp->lock);
                if (rdp->clip && rdp->ready) clip_send(rdp, text);
                free(text);
                break;
            }
        }
    }
}

// MARK: Schleife

static int reason(desk_rdp *rdp, uint32_t code) {
    if (rdp->refused) return DESK_RDP_UNTRUSTED;
    switch (code) {
        case FREERDP_ERROR_SUCCESS: return DESK_RDP_ENDED;
        case FREERDP_ERROR_AUTHENTICATION_FAILED: case FREERDP_ERROR_CONNECT_LOGON_FAILURE: case FREERDP_ERROR_CONNECT_WRONG_PASSWORD: case FREERDP_ERROR_CONNECT_NO_OR_MISSING_CREDENTIALS:
        case FREERDP_ERROR_CONNECT_ACCESS_DENIED: return DESK_RDP_LOGIN;
        case FREERDP_ERROR_DNS_ERROR: case FREERDP_ERROR_DNS_NAME_NOT_FOUND: case FREERDP_ERROR_CONNECT_FAILED: return DESK_RDP_UNREACHABLE;
        case FREERDP_ERROR_CONNECT_ACCOUNT_DISABLED: case FREERDP_ERROR_CONNECT_ACCOUNT_LOCKED_OUT: case FREERDP_ERROR_CONNECT_ACCOUNT_RESTRICTION: case FREERDP_ERROR_CONNECT_ACCOUNT_EXPIRED:
        case FREERDP_ERROR_CONNECT_LOGON_TYPE_NOT_GRANTED: case FREERDP_ERROR_INSUFFICIENT_PRIVILEGES: return DESK_RDP_LOCKED;
        default: return rdp->connected ? DESK_RDP_LOST : DESK_RDP_OTHER;
    }
}

int desk_rdp_run(desk_rdp *rdp, uint32_t *code) {
    freerdp *instance = rdp->context->instance;
    bool ok = freerdp_connect(instance), broken = false;
    while (ok && !rdp->stop && !freerdp_shall_disconnect_context(rdp->context)) {
        HANDLE handles[MAXIMUM_WAIT_OBJECTS] = { 0 };
        DWORD n = freerdp_get_event_handles(rdp->context, handles, MAXIMUM_WAIT_OBJECTS - 1);
        if (!n) break;
        handles[n++] = rdp->wake;
        if (WaitForMultipleObjects(n, handles, FALSE, rdp->due && rdp->since ? 100 : INFINITE) == WAIT_FAILED) break;
        if (rdp->stop) break;
        if (!freerdp_check_event_handles(rdp->context) && !client_auto_reconnect_ex(instance, NULL)) { broken = !freerdp_shall_disconnect_context(rdp->context); break; }
        // Vor dem Ende der Anmeldung verträgt der PC keinen Befehl. Bis dahin warten sie in der Schlange.
        if (freerdp_get_state(rdp->context) != CONNECTION_STATE_ACTIVE) { rdp->since = 0; still(rdp); continue; }
        if (!rdp->since) { rdp->since = GetTickCount64(); rdp->due |= rdp->hidden; }
        flush(rdp);
        tend(rdp);
    }
    *code = freerdp_get_last_error(rdp->context);
    int why = rdp->stop ? DESK_RDP_ENDED : reason(rdp, *code);
    if (broken && why == DESK_RDP_ENDED) why = DESK_RDP_LOST;
    if (!ok && why == DESK_RDP_ENDED && !rdp->stop) why = DESK_RDP_OTHER;
    if (ok) freerdp_disconnect(instance);
    return why;
}
