#pragma once
#include <stdbool.h>
#include <stdint.h>

/// Schmale Brücke zu FreeRDP. Alle Rückrufe kommen aus dem Faden, in dem `desk_rdp_run` läuft.
typedef struct desk_rdp desk_rdp;

typedef struct {
    void *owner;
    /// Verbunden, oder der Schreibtisch hat eine neue Größe.
    void (*size)(void *owner, uint32_t width, uint32_t height);
    /// Der Ausschnitt x, y, w, h im Bild (BGRA) ist neu.
    void (*paint)(void *owner, const uint8_t *pixels, uint32_t stride, uint32_t x, uint32_t y, uint32_t w, uint32_t h);
    /// Mauszeiger als BGRA. Ohne Bild: 0 = versteckt, 1 = normaler Pfeil in `w`.
    void (*cursor)(void *owner, const uint8_t *pixels, uint32_t w, uint32_t h, uint32_t hot_x, uint32_t hot_y);
    /// Unbekanntes Zertifikat. Darf warten, bis jemand geantwortet hat.
    bool (*trust)(void *owner, const char *fingerprint);
    /// Am PC wurde Text kopiert.
    void (*copied)(void *owner, const char *utf8);
    /// Am PC wird eingefügt, was hier kopiert ist. Antwort mit `desk_rdp_clip`.
    void (*wanted)(void *owner);
} desk_rdp_events;

typedef struct {
    const char *host;
    uint16_t port;
    const char *user;
    const char *domain;
    const char *password;
    /// Schreibbarer Ordner, in dem FreeRDP sich etwas merken darf.
    const char *folder;
    uint32_t width, height, scale;
    /// 0 = Ton hier, 1 = Ton bleibt am PC, 2 = aus.
    uint32_t sound;
    /// Tastaturbelegung von Windows, zum Beispiel 0x407 für Deutsch.
    uint32_t keyboard;
} desk_rdp_target;

enum { DESK_RDP_ENDED = 0, DESK_RDP_LOGIN, DESK_RDP_UNREACHABLE, DESK_RDP_UNTRUSTED, DESK_RDP_LOCKED, DESK_RDP_LOST, DESK_RDP_OTHER };

desk_rdp *desk_rdp_new(const desk_rdp_target *target, desk_rdp_events events);
/// Läuft, bis die Verbindung endet. Gibt den Grund zurück, `code` ist die Nummer von FreeRDP.
int desk_rdp_run(desk_rdp *rdp, uint32_t *code);
void desk_rdp_free(desk_rdp *rdp);

// Aus jedem Faden erlaubt, solange `desk_rdp_free` noch nicht lief.
void desk_rdp_stop(desk_rdp *rdp);
void desk_rdp_mouse(desk_rdp *rdp, uint16_t flags, uint16_t x, uint16_t y);
/// Die beiden Daumentasten der Maus.
void desk_rdp_side(desk_rdp *rdp, uint16_t flags, uint16_t x, uint16_t y);
/// Eine Taste nach Windows-Tastencode, unabhängig von der Belegung.
void desk_rdp_key(desk_rdp *rdp, uint32_t virtual_key, bool down);
/// Eine Taste nach ihrer Lage auf der Tastatur. 0x100 steht für die erweiterten Tasten.
void desk_rdp_scan(desk_rdp *rdp, uint32_t scan, bool down, bool again);
/// Lässt in Windows alle Tasten los und gleicht die Feststelltasten ab: 1 Rollen, 2 Num, 4 Feststellen.
void desk_rdp_sync(desk_rdp *rdp, uint16_t locks);
/// Hier wurde Text kopiert. Der Inhalt geht erst raus, wenn der PC danach fragt.
void desk_rdp_offer(desk_rdp *rdp);
void desk_rdp_clip(desk_rdp *rdp, const char *utf8);
/// Ändert die Größe des Schreibtischs im Betrieb. Kann der PC das nicht, passiert nichts.
void desk_rdp_size(desk_rdp *rdp, uint32_t width, uint32_t height);
/// Verdeckt schickt der PC keine Bilder, die Sitzung läuft dort weiter.
void desk_rdp_show(desk_rdp *rdp, bool on);
/// Bittet den PC um das ganze Bild.
void desk_rdp_refresh(desk_rdp *rdp);
void desk_rdp_char(desk_rdp *rdp, uint16_t utf16);
