/* Audio output through Core Audio, for macOS: the functions of pipewire.h
 * over one output unit (ADR 0047 "Update (2026-12-22)").
 *
 * The unit is the "default output" of macOS: it follows the output device
 * that the user selects, and converts from 48 kHz to the rate of the device.
 * Its render callback runs on Core Audio's real-time thread and calls the
 * Rust fill function, which must not block, allocate or log.
 *
 * Core Audio does not tell when a unit really plays, nor when its device
 * goes away without a replacement. So a timer on a serial dispatch queue
 * watches the count of cycles while the unit is active: the first cycle is
 * STREAMING, and no cycle for STALL_NS is ERROR. The state callback runs on
 * that queue, and on the thread that calls swb_audio_set_active. Only public
 * API is used. */

#include <errno.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include <AudioToolbox/AudioToolbox.h>
#include <CoreAudio/CoreAudio.h>
#include <CoreAudio/HostTime.h>
#include <dispatch/dispatch.h>

#include "pipewire.h"

#define SWB_CHANNELS 2u
#define SWB_RATE 48000u

/* The interval of the watch until the first cycle, and after it. */
#define START_POLL_NS (10 * NSEC_PER_MSEC)
#define RUN_POLL_NS (500 * NSEC_PER_MSEC)
/* The time without a cycle after which the output has failed. */
#define STALL_NS (2 * NSEC_PER_SEC)

struct SwbAudio {
    AudioUnit unit;
    void *opaque;
    swb_audio_fill_fn fill;
    swb_audio_state_fn state;
    /* The frames at 48 kHz between the time stamp of a cycle and the sound:
     * the latency of the unit and of its device. The watch reads it again,
     * because the user can select another device. */
    _Atomic int64_t latency;
    /* The render cycles so far. */
    _Atomic uint64_t cycles;
    dispatch_queue_t queue;
    dispatch_source_t timer;
    /* Used on `queue` only: the cycles at the last look, when they last
     * changed, and whether STREAMING was reported since the start. */
    uint64_t seen;
    uint64_t seen_at;
    int streaming;
};

/* The delay from now to the time at which the device plays the first frame of
 * the cycle, in frames at 48 kHz. */
static int64_t delay_frames(SwbAudio *a, const AudioTimeStamp *time) {
    int64_t ahead = 0;
    if (time && (time->mFlags & kAudioTimeStampHostTimeValid)) {
        UInt64 now = AudioGetCurrentHostTime();
        if (time->mHostTime > now) {
            UInt64 ns = AudioConvertHostTimeToNanos(time->mHostTime - now);
            /* A time stamp that is seconds ahead is wrong. */
            if (ns < 2000000000u)
                ahead = (int64_t)(ns * SWB_RATE / 1000000000u);
        }
    }
    return ahead + atomic_load_explicit(&a->latency, memory_order_relaxed);
}

static OSStatus on_render(void *data, AudioUnitRenderActionFlags *flags,
                          const AudioTimeStamp *time, UInt32 bus, UInt32 frames,
                          AudioBufferList *buffers) {
    (void)flags;
    (void)bus;
    SwbAudio *a = data;
    atomic_fetch_add_explicit(&a->cycles, 1, memory_order_relaxed);
    /* Not the format of set_up: nothing to write to. */
    if (!buffers || buffers->mNumberBuffers != 1 || !buffers->mBuffers[0].mData)
        return noErr;
    AudioBuffer *b = &buffers->mBuffers[0];
    uint32_t stride = (uint32_t)sizeof(float) * SWB_CHANNELS;
    uint32_t n = b->mDataByteSize / stride;
    if (frames < n)
        n = frames;
    if (n > 0)
        a->fill(a->opaque, b->mData, n, delay_frames(a, time));
    b->mDataByteSize = n * stride;
    return noErr;
}

/* A property of the output device of type UInt32, 0 if it has none. */
static UInt32 device_property(AudioDeviceID device, AudioObjectPropertySelector selector) {
    AudioObjectPropertyAddress address = {selector, kAudioDevicePropertyScopeOutput,
                                          kAudioObjectPropertyElementMain};
    UInt32 value = 0;
    UInt32 size = sizeof value;
    if (AudioObjectGetPropertyData(device, &address, 0, NULL, &size, &value) != noErr)
        return 0;
    return value;
}

/* The latency of the unit and its device, in frames at 48 kHz. */
static int64_t latency_frames_of(AudioUnit unit) {
    Float64 seconds = 0;
    UInt32 size = sizeof seconds;
    if (AudioUnitGetProperty(unit, kAudioUnitProperty_Latency, kAudioUnitScope_Global, 0, &seconds,
                             &size) != noErr)
        seconds = 0;
    AudioDeviceID device = kAudioObjectUnknown;
    size = sizeof device;
    if (AudioUnitGetProperty(unit, kAudioOutputUnitProperty_CurrentDevice, kAudioUnitScope_Global,
                             0, &device, &size) == noErr &&
        device != kAudioObjectUnknown) {
        AudioObjectPropertyAddress address = {kAudioDevicePropertyNominalSampleRate,
                                              kAudioObjectPropertyScopeGlobal,
                                              kAudioObjectPropertyElementMain};
        Float64 rate = 0;
        size = sizeof rate;
        if (AudioObjectGetPropertyData(device, &address, 0, NULL, &size, &rate) == noErr &&
            rate >= 1000)
            seconds += (device_property(device, kAudioDevicePropertyLatency) +
                        device_property(device, kAudioDevicePropertySafetyOffset)) /
                       rate;
    }
    /* Wireless devices have up to some tenths of a second. */
    if (!(seconds >= 0 && seconds < 5))
        return 0;
    return (int64_t)(seconds * SWB_RATE);
}

/* True if the system has an output device. */
static int has_device(void) {
    AudioObjectPropertyAddress address = {kAudioHardwarePropertyDefaultOutputDevice,
                                          kAudioObjectPropertyScopeGlobal,
                                          kAudioObjectPropertyElementMain};
    AudioDeviceID device = kAudioObjectUnknown;
    UInt32 size = sizeof device;
    return AudioObjectGetPropertyData(kAudioObjectSystemObject, &address, 0, NULL, &size,
                                      &device) == noErr &&
           device != kAudioObjectUnknown;
}

static OSStatus set_up(SwbAudio *a, uint32_t latency_frames, const char **step) {
    AudioStreamBasicDescription format = {
        .mSampleRate = SWB_RATE,
        .mFormatID = kAudioFormatLinearPCM,
        .mFormatFlags = kAudioFormatFlagsNativeFloatPacked,
        .mBytesPerPacket = sizeof(float) * SWB_CHANNELS,
        .mFramesPerPacket = 1,
        .mBytesPerFrame = sizeof(float) * SWB_CHANNELS,
        .mChannelsPerFrame = SWB_CHANNELS,
        .mBitsPerChannel = 8 * sizeof(float),
    };
    *step = "the stream format";
    OSStatus r = AudioUnitSetProperty(a->unit, kAudioUnitProperty_StreamFormat,
                                      kAudioUnitScope_Input, 0, &format, sizeof format);
    if (r != noErr)
        return r;
    AURenderCallbackStruct callback = {on_render, a};
    *step = "the render callback";
    r = AudioUnitSetProperty(a->unit, kAudioUnitProperty_SetRenderCallback, kAudioUnitScope_Input,
                             0, &callback, sizeof callback);
    if (r != noErr)
        return r;
    /* A wish: the device keeps its own size if it cannot have this one. */
    UInt32 frames = latency_frames;
    (void)AudioUnitSetProperty(a->unit, kAudioDevicePropertyBufferFrameSize,
                               kAudioUnitScope_Global, 0, &frames, sizeof frames);
    *step = "AudioUnitInitialize";
    r = AudioUnitInitialize(a->unit);
    if (r != noErr)
        return r;
    atomic_store(&a->latency, latency_frames_of(a->unit));
    *step = "AudioOutputUnitStart";
    return AudioOutputUnitStart(a->unit);
}

static uint64_t now_ns(void) {
    return clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
}

static void set_timer(SwbAudio *a, uint64_t interval) {
    dispatch_source_set_timer(a->timer, dispatch_time(DISPATCH_TIME_NOW, (int64_t)interval),
                              interval, interval / 10);
}

/* On the queue: looks at the cycles of the active unit. */
static void watch(void *data) {
    SwbAudio *a = data;
    uint64_t cycles = atomic_load_explicit(&a->cycles, memory_order_relaxed);
    uint64_t now = now_ns();
    if (cycles != a->seen) {
        a->seen = cycles;
        a->seen_at = now;
        if (a->streaming) {
            atomic_store_explicit(&a->latency, latency_frames_of(a->unit), memory_order_relaxed);
        } else {
            a->streaming = 1;
            set_timer(a, RUN_POLL_NS);
            a->state(a->opaque, SWB_AUDIO_STREAMING);
        }
    } else if (now - a->seen_at >= STALL_NS) {
        dispatch_source_set_timer(a->timer, DISPATCH_TIME_FOREVER, DISPATCH_TIME_FOREVER, 0);
        a->state(a->opaque, SWB_AUDIO_ERROR);
    }
}

/* On the queue: starts the watch of a unit that was started. */
static void watch_start(void *data) {
    SwbAudio *a = data;
    a->seen = atomic_load_explicit(&a->cycles, memory_order_relaxed);
    a->seen_at = now_ns();
    a->streaming = 0;
    set_timer(a, START_POLL_NS);
}

/* On the queue: stops the watch. */
static void watch_stop(void *data) {
    SwbAudio *a = data;
    dispatch_source_set_timer(a->timer, DISPATCH_TIME_FOREVER, DISPATCH_TIME_FOREVER, 0);
}

static void no_work(void *data) {
    (void)data;
}

int swb_audio_open(uint32_t latency_frames, void *opaque, swb_audio_fill_fn fill,
                   swb_audio_state_fn state, SwbAudio **out, char *err, size_t err_len) {
    *out = NULL;
    if (!fill || !state) {
        snprintf(err, err_len, "no callback");
        return -EINVAL;
    }
    /* The unit starts without a device too, but then no cycle runs. */
    if (!has_device()) {
        snprintf(err, err_len, "no audio output device");
        return -ENODEV;
    }
    AudioComponentDescription description = {
        .componentType = kAudioUnitType_Output,
        .componentSubType = kAudioUnitSubType_DefaultOutput,
        .componentManufacturer = kAudioUnitManufacturer_Apple,
    };
    AudioComponent component = AudioComponentFindNext(NULL, &description);
    if (!component) {
        snprintf(err, err_len, "no output unit");
        return -ENODEV;
    }
    SwbAudio *a = calloc(1, sizeof *a);
    if (!a) {
        snprintf(err, err_len, "out of memory");
        return -ENOMEM;
    }
    a->opaque = opaque;
    a->fill = fill;
    a->state = state;
    a->queue = dispatch_queue_create("swb-audio", DISPATCH_QUEUE_SERIAL);
    a->timer = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, a->queue);
    dispatch_set_context(a->timer, a);
    dispatch_source_set_event_handler_f(a->timer, watch);
    dispatch_source_set_timer(a->timer, DISPATCH_TIME_FOREVER, DISPATCH_TIME_FOREVER, 0);
    dispatch_resume(a->timer);
    OSStatus r = AudioComponentInstanceNew(component, &a->unit);
    if (r != noErr) {
        snprintf(err, err_len, "AudioComponentInstanceNew: status %d", (int)r);
        a->unit = NULL;
        swb_audio_close(a);
        return -EIO;
    }
    const char *step = "";
    r = set_up(a, latency_frames, &step);
    if (r != noErr) {
        snprintf(err, err_len, "%s: status %d", step, (int)r);
        swb_audio_close(a);
        return -EIO;
    }
    *out = a;
    dispatch_sync_f(a->queue, a, watch_start);
    return 0;
}

void swb_audio_set_active(SwbAudio *a, int active) {
    if (!a)
        return;
    if (active) {
        if (AudioOutputUnitStart(a->unit) == noErr)
            dispatch_sync_f(a->queue, a, watch_start);
        else
            a->state(a->opaque, SWB_AUDIO_ERROR);
    } else {
        /* After these two, no callback runs. */
        dispatch_sync_f(a->queue, a, watch_stop);
        (void)AudioOutputUnitStop(a->unit);
        a->state(a->opaque, SWB_AUDIO_PAUSED);
    }
}

void swb_audio_close(SwbAudio *a) {
    if (!a)
        return;
    /* No new watch starts after the cancel, and the empty work waits for one
     * that runs. */
    dispatch_source_cancel(a->timer);
    dispatch_sync_f(a->queue, a, no_work);
    if (a->unit) {
        (void)AudioOutputUnitStop(a->unit);
        (void)AudioUnitUninitialize(a->unit);
        (void)AudioComponentInstanceDispose(a->unit);
    }
    dispatch_release(a->timer);
    dispatch_release(a->queue);
    free(a);
}
