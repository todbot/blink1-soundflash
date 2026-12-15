// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later
#import "sf_tap.h"

#import <Accelerate/Accelerate.h>
#import <AppKit/AppKit.h>
#import <CoreAudio/AudioHardwareTapping.h>
#import <CoreAudio/CATapDescription.h>
#import <CoreAudio/CoreAudio.h>
#import <Foundation/Foundation.h>

struct sf_tap {
    AudioObjectID tap_id;
    AudioObjectID agg_id;
    AudioDeviceIOProcID proc_id;
};

static AudioObjectPropertyAddress global_addr(AudioObjectPropertySelector sel) {
    return (AudioObjectPropertyAddress){
        sel, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain};
}

static NSArray<NSNumber *> *process_objects(void) {
    AudioObjectPropertyAddress addr =
        global_addr(kAudioHardwarePropertyProcessObjectList);
    UInt32 size = 0;
    if (AudioObjectGetPropertyDataSize(kAudioObjectSystemObject, &addr, 0, NULL,
                                       &size) != noErr) {
        return @[];
    }
    NSMutableData *data = [NSMutableData dataWithLength:size];
    if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &addr, 0, NULL,
                                   &size, data.mutableBytes) != noErr) {
        return @[];
    }
    const AudioObjectID *ids = data.bytes;
    NSMutableArray<NSNumber *> *out = [NSMutableArray array];
    for (UInt32 i = 0; i < size / sizeof(AudioObjectID); i++) {
        [out addObject:@(ids[i])];
    }
    return out;
}

static pid_t process_pid(AudioObjectID obj) {
    AudioObjectPropertyAddress addr = global_addr(kAudioProcessPropertyPID);
    pid_t pid = -1;
    UInt32 size = sizeof(pid);
    AudioObjectGetPropertyData(obj, &addr, 0, NULL, &size, &pid);
    return pid;
}

static NSString *process_bundle_id(AudioObjectID obj) {
    AudioObjectPropertyAddress addr = global_addr(kAudioProcessPropertyBundleID);
    CFStringRef s = NULL;
    UInt32 size = sizeof(s);
    if (AudioObjectGetPropertyData(obj, &addr, 0, NULL, &size, &s) != noErr ||
        s == NULL) {
        return @"";
    }
    return CFBridgingRelease(s);
}

static BOOL process_is_running_output(AudioObjectID obj) {
    AudioObjectPropertyAddress addr =
        global_addr(kAudioProcessPropertyIsRunningOutput);
    UInt32 v = 0;
    UInt32 size = sizeof(v);
    AudioObjectGetPropertyData(obj, &addr, 0, NULL, &size, &v);
    return v != 0;
}

// Undocumented but long-stable libsystem call: the pid macOS holds
// responsible for another, e.g. Safari for its WebKit media process.
extern pid_t responsibility_get_pid_responsible_for_pid(pid_t);

static NSString *owner_bundle_id(pid_t pid) {
    pid_t owner = responsibility_get_pid_responsible_for_pid(pid);
    if (owner <= 0) return @"";
    return [NSRunningApplication runningApplicationWithProcessIdentifier:owner]
               .bundleIdentifier
               ?: @"";
}

// Does this audio process belong to the app `want`? An app's sound often
// comes from another process: its own helper ("<want>.helper"), or a
// shared system one that only the responsible pid ties back to it.
static BOOL process_belongs_to(AudioObjectID obj, NSString *want) {
    NSString *bid = process_bundle_id(obj);
    return [bid isEqualToString:want] ||
           [bid hasPrefix:[want stringByAppendingString:@"."]] ||
           [owner_bundle_id(process_pid(obj)) isEqualToString:want];
}

int sf_matching_pids(const char *bundle_id, int32_t *out, int max_count) {
    @autoreleasepool {
        NSString *want = @(bundle_id);
        int n = 0;
        for (NSNumber *num in process_objects()) {
            if (n >= max_count) break;
            AudioObjectID obj = num.unsignedIntValue;
            if (process_belongs_to(obj, want)) out[n++] = process_pid(obj);
        }
        return n;
    }
}

int sf_list_processes(sf_proc_info *out, int max_count) {
    @autoreleasepool {
        int n = 0;
        for (NSNumber *num in process_objects()) {
            if (n >= max_count) break;
            AudioObjectID obj = num.unsignedIntValue;
            sf_proc_info *p = &out[n++];
            memset(p, 0, sizeof(*p));
            p->pid = process_pid(obj);
            p->is_running_output = process_is_running_output(obj);
            strlcpy(p->bundle_id, process_bundle_id(obj).UTF8String ?: "",
                    sizeof(p->bundle_id));
            NSRunningApplication *app = [NSRunningApplication
                runningApplicationWithProcessIdentifier:p->pid];
            strlcpy(p->name, app.localizedName.UTF8String ?: "", sizeof(p->name));
            strlcpy(p->owner, owner_bundle_id(p->pid).UTF8String ?: "",
                    sizeof(p->owner));
        }
        return n;
    }
}

int sf_list_apps(sf_proc_info *out, int max_count) {
    @autoreleasepool {
        NSMutableArray<NSNumber *> *playing = [NSMutableArray array];
        for (NSNumber *num in process_objects()) {
            if (process_is_running_output(num.unsignedIntValue)) {
                [playing addObject:num];
            }
        }
        int n = 0;
        for (NSRunningApplication *app in
             NSWorkspace.sharedWorkspace.runningApplications) {
            if (n >= max_count) break;
            NSString *bid = app.bundleIdentifier;
            if (app.activationPolicy != NSApplicationActivationPolicyRegular ||
                bid.length == 0) {
                continue;
            }
            sf_proc_info *p = &out[n++];
            memset(p, 0, sizeof(*p));
            p->pid = app.processIdentifier;
            strlcpy(p->bundle_id, bid.UTF8String ?: "", sizeof(p->bundle_id));
            strlcpy(p->name, app.localizedName.UTF8String ?: "", sizeof(p->name));
            for (NSNumber *num in playing) {
                if (process_belongs_to(num.unsignedIntValue, bid)) {
                    p->is_running_output = 1;
                }
            }
        }
        return n;
    }
}

int sf_is_app_running(const char *bundle_id) {
    @autoreleasepool {
        return [NSRunningApplication
                   runningApplicationsWithBundleIdentifier:@(bundle_id)]
                   .count > 0;
    }
}

int sf_is_playing(const char *bundle_id) {
    @autoreleasepool {
        NSString *want = bundle_id ? @(bundle_id) : nil;
        for (NSNumber *num in process_objects()) {
            AudioObjectID obj = num.unsignedIntValue;
            if (!process_is_running_output(obj)) continue;
            if (want ? process_belongs_to(obj, want)
                     : process_pid(obj) != getpid()) {
                return 1;
            }
        }
        return 0;
    }
}

static CATapDescription *tap_description(const char *bundle_id, int32_t pid) {
    if (bundle_id == NULL && pid <= 0) {
        return [[CATapDescription alloc] initStereoGlobalTapButExcludeProcesses:@[]];
    }
    NSString *want = bundle_id ? @(bundle_id) : nil;
    NSMutableArray<NSNumber *> *objs = [NSMutableArray array];
    for (NSNumber *num in process_objects()) {
        AudioObjectID obj = num.unsignedIntValue;
        BOOL match;
        if (want) {
            match = process_belongs_to(obj, want);
        } else {
            match = process_pid(obj) == pid;
        }
        if (match) [objs addObject:num];
    }
    if (objs.count == 0) return nil;
    return [[CATapDescription alloc] initStereoMixdownOfProcesses:objs];
}

int sf_tap_start(const char *bundle_id, int32_t pid, sf_level_cb cb, void *ctx,
                 sf_tap_t **out_tap) {
    @autoreleasepool {
        *out_tap = NULL;
        CATapDescription *desc = tap_description(bundle_id, pid);
        if (desc == nil) return SF_ERR_NO_PROCESS;
        desc.UUID = [NSUUID UUID];
        desc.name = @"blink1-soundflash";
        desc.muteBehavior = CATapUnmuted;
        desc.privateTap = YES;

        sf_tap_t *t = calloc(1, sizeof(*t));
        OSStatus err = AudioHardwareCreateProcessTap(desc, &t->tap_id);
        if (err != noErr) {
            t->tap_id = kAudioObjectUnknown;
            sf_tap_stop(t);
            return err;
        }

        AudioObjectPropertyAddress fmt_addr = global_addr(kAudioTapPropertyFormat);
        AudioStreamBasicDescription fmt = {0};
        UInt32 size = sizeof(fmt);
        err = AudioObjectGetPropertyData(t->tap_id, &fmt_addr, 0, NULL, &size, &fmt);
        if (err == noErr &&
            (fmt.mFormatID != kAudioFormatLinearPCM ||
             !(fmt.mFormatFlags & kAudioFormatFlagIsFloat) ||
             fmt.mBitsPerChannel != 32)) {
            err = SF_ERR_BAD_FORMAT;
        }
        if (err != noErr) {
            sf_tap_stop(t);
            return err;
        }

        // The aggregate holds only the tap, no output sub-device: a
        // sub-device with inputs (headset, USB interface) would add its
        // mic to our input buffers.
        NSDictionary *agg = @{
            @kAudioAggregateDeviceNameKey : @"blink1-soundflash",
            @kAudioAggregateDeviceUIDKey : NSUUID.UUID.UUIDString,
            @kAudioAggregateDeviceIsPrivateKey : @YES,
            @kAudioAggregateDeviceIsStackedKey : @NO,
            @kAudioAggregateDeviceTapAutoStartKey : @YES,
            @kAudioAggregateDeviceSubDeviceListKey : @[],
            @kAudioAggregateDeviceTapListKey : @[ @{
                @kAudioSubTapUIDKey : desc.UUID.UUIDString,
                @kAudioSubTapDriftCompensationKey : @YES,
            } ],
        };
        err = AudioHardwareCreateAggregateDevice((__bridge CFDictionaryRef)agg,
                                                 &t->agg_id);
        if (err != noErr) {
            t->agg_id = kAudioObjectUnknown;
            sf_tap_stop(t);
            return err;
        }

        // NULL queue: the block runs on the real-time IO thread, so it
        // must only do math and call cb.
        err = AudioDeviceCreateIOProcIDWithBlock(
            &t->proc_id, t->agg_id, NULL,
            ^(const AudioTimeStamp *now, const AudioBufferList *in,
              const AudioTimeStamp *in_time, AudioBufferList *out,
              const AudioTimeStamp *out_time) {
                float sumsq = 0, peak = 0;
                vDSP_Length total = 0;
                for (UInt32 i = 0; i < in->mNumberBuffers; i++) {
                    const AudioBuffer *b = &in->mBuffers[i];
                    vDSP_Length n = b->mDataByteSize / sizeof(float);
                    if (b->mData == NULL || n == 0) continue;
                    float s = 0, p = 0;
                    vDSP_svesq(b->mData, 1, &s, n);
                    vDSP_maxmgv(b->mData, 1, &p, n);
                    sumsq += s;
                    if (p > peak) peak = p;
                    total += n;
                }
                cb(ctx, total ? sqrtf(sumsq / total) : 0, peak);
            });
        if (err != noErr) {
            t->proc_id = NULL;
            sf_tap_stop(t);
            return err;
        }

        err = AudioDeviceStart(t->agg_id, t->proc_id);
        if (err != noErr) {
            sf_tap_stop(t);
            return err;
        }
        *out_tap = t;
        return 0;
    }
}

void sf_tap_stop(sf_tap_t *t) {
    if (t == NULL) return;
    if (t->proc_id != NULL) {
        AudioDeviceStop(t->agg_id, t->proc_id);
        AudioDeviceDestroyIOProcID(t->agg_id, t->proc_id);
    }
    if (t->agg_id != kAudioObjectUnknown) {
        AudioHardwareDestroyAggregateDevice(t->agg_id);
    }
    if (t->tap_id != kAudioObjectUnknown) {
        AudioHardwareDestroyProcessTap(t->tap_id);
    }
    free(t);
}

static sf_change_cb g_change_cb;
static void *g_change_ctx;

static void fire_change(int reason) {
    sf_change_cb cb = g_change_cb;
    if (cb) cb(g_change_ctx, reason);
}

void sf_set_change_listener(sf_change_cb cb, void *ctx) {
    g_change_ctx = ctx;
    g_change_cb = cb;

    static dispatch_once_t once;
    dispatch_once(&once, ^{
        dispatch_queue_t q = dispatch_queue_create(
            "com.thingm.blink1-soundflash.change", DISPATCH_QUEUE_SERIAL);
        AudioObjectPropertyAddress procs =
            global_addr(kAudioHardwarePropertyProcessObjectList);
        AudioObjectAddPropertyListenerBlock(
            kAudioObjectSystemObject, &procs, q,
            ^(UInt32 n, const AudioObjectPropertyAddress *addrs) {
                fire_change(SF_CHANGE_PROCESSES);
            });
        AudioObjectPropertyAddress device =
            global_addr(kAudioHardwarePropertyDefaultOutputDevice);
        AudioObjectAddPropertyListenerBlock(
            kAudioObjectSystemObject, &device, q,
            ^(UInt32 n, const AudioObjectPropertyAddress *addrs) {
                fire_change(SF_CHANGE_DEVICE);
            });

        NSNotificationCenter *nc = NSWorkspace.sharedWorkspace.notificationCenter;
        NSDictionary<NSNotificationName, NSNumber *> *notes = @{
            NSWorkspaceDidLaunchApplicationNotification : @SF_CHANGE_PROCESSES,
            NSWorkspaceDidTerminateApplicationNotification : @SF_CHANGE_PROCESSES,
            NSWorkspaceDidWakeNotification : @SF_CHANGE_WAKE,
        };
        for (NSNotificationName name in notes) {
            int reason = notes[name].intValue;
            [nc addObserverForName:name
                            object:nil
                             queue:nil
                        usingBlock:^(NSNotification *note) {
                            fire_change(reason);
                        }];
        }
    });
}
