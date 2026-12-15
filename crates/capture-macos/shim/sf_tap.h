// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later

// C API over Core Audio process taps. All Core Audio object lifetimes stay
// on the Objective-C side.

#ifndef SF_TAP_H
#define SF_TAP_H

#include <stdint.h>

// sf_tap_start results that aren't an OSStatus
#define SF_ERR_NO_PROCESS 1  // no audio process matches the bundle ID / pid
#define SF_ERR_BAD_FORMAT 2  // tap isn't 32-bit float PCM

typedef struct sf_tap sf_tap_t;

// Called on the real-time audio thread. Linear levels, 1.0 = full scale.
typedef void (*sf_level_cb)(void *ctx, float rms, float peak);

#define SF_CHANGE_PROCESSES 0  // audio process list, app launch / quit
#define SF_CHANGE_DEVICE 1     // default output device
#define SF_CHANGE_WAKE 2

typedef void (*sf_change_cb)(void *ctx, int reason);

typedef struct {
    int32_t pid;
    char bundle_id[256];  // "" for processes without a bundle
    char name[256];       // localized app name, or ""
    char owner[256];      // bundle ID of the app responsible for it, or ""
    uint8_t is_running_output;
} sf_proc_info;

// Every process known to the audio system.
// Fills up to max_count entries. Returns the number filled.
int sf_list_processes(sf_proc_info *out, int max_count);

// Running regular (Dock) apps, whether or not they have used audio yet.
// is_running_output covers the app's helper processes too.
int sf_list_apps(sf_proc_info *out, int max_count);

// 1 if an app with this bundle ID is running (any kind, incl. menu bar
// only apps).
int sf_is_app_running(const char *bundle_id);

// 1 if an audio process is running output right now: one of this app's
// (helpers included), or with NULL any process but our own.
int sf_is_playing(const char *bundle_id);

// Pids of the audio processes that belong to this app: the ones a tap on
// it is built from. Fills up to max_count. Returns the number filled.
int sf_matching_pids(const char *bundle_id, int32_t *out, int max_count);

// Taps every audio process that belongs to the app bundle_id: its own, its
// helpers ("<bundle_id>.*"), and system helpers working for it (WebKit's
// media process). With bundle_id NULL, taps the process `pid`, or all
// system audio if pid <= 0.
// Returns 0, an SF_ERR_*, or an OSStatus.
int sf_tap_start(const char *bundle_id, int32_t pid, sf_level_cb cb, void *ctx,
                 sf_tap_t **out_tap);

// cb is never called after this returns. NULL is ok.
void sf_tap_stop(sf_tap_t *tap);

// The app launch / quit and wake notifications need a running main run
// loop.
void sf_set_change_listener(sf_change_cb cb, void *ctx);

#endif
