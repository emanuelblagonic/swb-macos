/* HEVC video through VideoToolbox, the decoders of macOS (ADR 0209).
 *
 * A session decodes one sample at a time: swb_vt_decode returns when the picture is there, in the
 * order of the samples. The caller puts the pictures in the order of their times. The decoder itself
 * runs in a process of the system; this file only hands over the bytes and takes the pictures. That
 * process can run on for ever with a damaged stream, so a decode has a time limit.
 * Only public API is used. */

#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>

#include <CoreFoundation/CoreFoundation.h>
#include <CoreMedia/CoreMedia.h>
#include <CoreVideo/CoreVideo.h>
#include <VideoToolbox/VideoToolbox.h>
#include <dispatch/dispatch.h>

#include "videotoolbox.h"

struct SwbVt {
    CMVideoFormatDescriptionRef format;
    VTDecompressionSessionRef session;
    /* The calls that wait for the decoder run here, one after the other. */
    dispatch_queue_t queue;
    /* A sample got no answer: the queue stands still, perhaps for ever. */
    int stuck;
};

struct SwbVtImage {
    CVPixelBufferRef buffer;
};

/* Sessions that a sample stopped and that have not ended. The system has no way to stop one: a call
 * of VTDecompressionSessionInvalidate from another thread does not return either. */
static _Atomic int stuck_sessions;

/* The decode of one sample. The caller and the queue own it together: the caller may have stopped
 * to wait when the decode ends. */
struct job {
    _Atomic int owners;
    VTDecompressionSessionRef session;
    CMSampleBufferRef sample;
    dispatch_semaphore_t done;
    OSStatus status;
    CVPixelBufferRef buffer;
};

/* Takes over `sample`, also when it fails. */
static struct job *job_new(VTDecompressionSessionRef session, CMSampleBufferRef sample) {
    struct job *job = calloc(1, sizeof *job);
    if (job)
        job->done = dispatch_semaphore_create(0);
    if (!job || !job->done) {
        CFRelease(sample);
        free(job);
        return NULL;
    }
    atomic_init(&job->owners, 2);
    job->session = (VTDecompressionSessionRef)CFRetain(session);
    job->sample = sample;
    return job;
}

static void job_release(struct job *job) {
    if (atomic_fetch_sub(&job->owners, 1) != 1)
        return;
    if (job->buffer)
        CVPixelBufferRelease(job->buffer);
    CFRelease(job->sample);
    CFRelease(job->session);
    dispatch_release(job->done);
    free(job);
}

/* A pixel format of two planes (Y; Cb and Cr in turns). Samples of 10 bits are in the high bits of
 * 16. */
struct layout {
    OSType type;
    int chroma;
    int bits;
    int full_range;
};

static const struct layout LAYOUTS[] = {
    {kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, SWB_VT_HALF, 8, 0},
    {kCVPixelFormatType_420YpCbCr8BiPlanarFullRange, SWB_VT_HALF, 8, 1},
    {kCVPixelFormatType_422YpCbCr8BiPlanarVideoRange, SWB_VT_HALF_WIDTH, 8, 0},
    {kCVPixelFormatType_422YpCbCr8BiPlanarFullRange, SWB_VT_HALF_WIDTH, 8, 1},
    {kCVPixelFormatType_444YpCbCr8BiPlanarVideoRange, SWB_VT_FULL, 8, 0},
    {kCVPixelFormatType_444YpCbCr8BiPlanarFullRange, SWB_VT_FULL, 8, 1},
    {kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange, SWB_VT_HALF, 10, 0},
    {kCVPixelFormatType_420YpCbCr10BiPlanarFullRange, SWB_VT_HALF, 10, 1},
    {kCVPixelFormatType_422YpCbCr10BiPlanarVideoRange, SWB_VT_HALF_WIDTH, 10, 0},
    {kCVPixelFormatType_422YpCbCr10BiPlanarFullRange, SWB_VT_HALF_WIDTH, 10, 1},
    {kCVPixelFormatType_444YpCbCr10BiPlanarVideoRange, SWB_VT_FULL, 10, 0},
    {kCVPixelFormatType_444YpCbCr10BiPlanarFullRange, SWB_VT_FULL, 10, 1},
};
#define LAYOUT_COUNT (sizeof LAYOUTS / sizeof LAYOUTS[0])

static const struct layout *layout_of(CVPixelBufferRef buffer) {
    const OSType type = CVPixelBufferGetPixelFormatType(buffer);
    for (size_t i = 0; i < LAYOUT_COUNT; i++) {
        if (LAYOUTS[i].type == type)
            return &LAYOUTS[i];
    }
    return NULL;
}

/* The pixel format for the pictures of `format`: the subsampling and the depth of the SPS, and the
 * range that the system read from it. So the decoder converts nothing. */
static int pixel_format(CMVideoFormatDescriptionRef format, int chroma, int bits, OSType *out) {
    const CFTypeRef full =
        CMFormatDescriptionGetExtension(format, kCMFormatDescriptionExtension_FullRangeVideo);
    const int full_range = full && CFGetTypeID(full) == CFBooleanGetTypeID() &&
                           CFBooleanGetValue((CFBooleanRef)full);
    for (size_t i = 0; i < LAYOUT_COUNT; i++) {
        if (LAYOUTS[i].chroma == chroma && LAYOUTS[i].bits == bits &&
            LAYOUTS[i].full_range == full_range) {
            *out = LAYOUTS[i].type;
            return SWB_VT_OK;
        }
    }
    return SWB_VT_FORMAT;
}

static void take(void *opaque, void *frame, OSStatus status, VTDecodeInfoFlags flags,
                 CVImageBufferRef image, CMTime pts, CMTime duration) {
    (void)opaque;
    (void)flags;
    (void)pts;
    (void)duration;
    struct job *job = frame;
    job->status = status;
    if (status == noErr && image && !job->buffer &&
        CFGetTypeID(image) == CVPixelBufferGetTypeID())
        job->buffer = CVPixelBufferRetain((CVPixelBufferRef)image);
}

/* On the queue. Without the flag for asynchronous work the callback has run when the decode returns;
 * the wait after it makes sure, because the callback writes to the job. */
static void run(void *context) {
    struct job *job = context;
    const OSStatus status =
        VTDecompressionSessionDecodeFrame(job->session, job->sample, 0, job, NULL);
    VTDecompressionSessionWaitForAsynchronousFrames(job->session);
    if (status != noErr)
        job->status = status;
    dispatch_semaphore_signal(job->done);
    job_release(job);
}

static CFDictionaryRef picture_attributes(OSType type) {
    const int32_t value = (int32_t)type;
    const CFNumberRef number = CFNumberCreate(NULL, kCFNumberSInt32Type, &value);
    if (!number)
        return NULL;
    const void *keys[] = {kCVPixelBufferPixelFormatTypeKey};
    const void *values[] = {number};
    const CFDictionaryRef attributes =
        CFDictionaryCreate(NULL, keys, values, 1, &kCFTypeDictionaryKeyCallBacks,
                           &kCFTypeDictionaryValueCallBacks);
    CFRelease(number);
    return attributes;
}

int swb_vt_open(const uint8_t *const *sets, const size_t *sizes, size_t count, int length_size,
                int chroma, int bits, SwbVt **out) {
    if (!out)
        return SWB_VT_INVALID;
    *out = NULL;
    if (!sets || !sizes || count == 0 ||
        (length_size != 1 && length_size != 2 && length_size != 4))
        return SWB_VT_INVALID;
    if (atomic_load(&stuck_sessions) >= SWB_VT_MAX_STUCK)
        return SWB_VT_STUCK;
    SwbVt *v = calloc(1, sizeof *v);
    if (!v)
        return SWB_VT_MEMORY;
    v->queue = dispatch_queue_create("swb.videotoolbox", DISPATCH_QUEUE_SERIAL);
    if (!v->queue) {
        swb_vt_close(v);
        return SWB_VT_MEMORY;
    }
    OSStatus status = CMVideoFormatDescriptionCreateFromHEVCParameterSets(
        NULL, count, sets, sizes, length_size, NULL, &v->format);
    OSType type = 0;
    if (status == noErr)
        status = pixel_format(v->format, chroma, bits, &type);
    if (status == noErr) {
        const CFDictionaryRef attributes = picture_attributes(type);
        const VTDecompressionOutputCallbackRecord callback = {take, NULL};
        status = attributes ? VTDecompressionSessionCreate(NULL, v->format, NULL, attributes,
                                                           &callback, &v->session)
                            : SWB_VT_MEMORY;
        if (attributes)
            CFRelease(attributes);
    }
    if (status != noErr) {
        swb_vt_close(v);
        return status;
    }
    *out = v;
    return SWB_VT_OK;
}

int swb_vt_update(SwbVt *v, const uint8_t *const *sets, const size_t *sizes, size_t count,
                  int length_size) {
    if (!v || !v->session || v->stuck || !sets || !sizes || count == 0 ||
        (length_size != 1 && length_size != 2 && length_size != 4))
        return SWB_VT_INVALID;
    CMVideoFormatDescriptionRef format = NULL;
    const OSStatus status = CMVideoFormatDescriptionCreateFromHEVCParameterSets(
        NULL, count, sets, sizes, length_size, NULL, &format);
    if (status != noErr)
        return status;
    if (!VTDecompressionSessionCanAcceptFormatDescription(v->session, format)) {
        CFRelease(format);
        return SWB_VT_FORMAT;
    }
    CFRelease(v->format);
    v->format = format;
    return SWB_VT_OK;
}

/* A sample with a copy of the data. */
static OSStatus make_sample(CMVideoFormatDescriptionRef format, const uint8_t *data, size_t size,
                            CMSampleBufferRef *out) {
    CMBlockBufferRef block = NULL;
    OSStatus status = CMBlockBufferCreateWithMemoryBlock(NULL, NULL, size, NULL, NULL, 0, size,
                                                         kCMBlockBufferAssureMemoryNowFlag, &block);
    if (status == noErr)
        status = CMBlockBufferReplaceDataBytes(data, block, 0, size);
    if (status == noErr)
        status = CMSampleBufferCreateReady(NULL, block, format, 1, 0, NULL, 1, &size, out);
    if (block)
        CFRelease(block);
    return status;
}

int swb_vt_decode(SwbVt *v, const uint8_t *data, size_t size, int timeout_ms, SwbVtImage **out) {
    if (!out)
        return SWB_VT_INVALID;
    *out = NULL;
    if (!v || !v->session || v->stuck || !data || size == 0 || timeout_ms <= 0)
        return SWB_VT_INVALID;
    CMSampleBufferRef sample = NULL;
    OSStatus status = make_sample(v->format, data, size, &sample);
    if (status != noErr)
        return status;
    struct job *job = job_new(v->session, sample);
    if (!job)
        return SWB_VT_MEMORY;
    dispatch_async_f(v->queue, job, run);
    const dispatch_time_t end =
        dispatch_time(DISPATCH_TIME_NOW, timeout_ms * (int64_t)NSEC_PER_MSEC);
    if (dispatch_semaphore_wait(job->done, end) != 0) {
        v->stuck = 1;
        atomic_fetch_add(&stuck_sessions, 1);
        status = SWB_VT_STUCK;
    } else if (job->status != noErr) {
        status = job->status;
    } else if (job->buffer) {
        SwbVtImage *image = calloc(1, sizeof *image);
        if (image) {
            image->buffer = job->buffer;
            job->buffer = NULL;
            *out = image;
        } else {
            status = SWB_VT_MEMORY;
        }
    }
    job_release(job);
    if (status == kVTInvalidSessionErr || status == kVTVideoDecoderMalfunctionErr ||
        status == kVTVideoDecoderNotAvailableNowErr)
        return SWB_VT_LOST;
    return status;
}

static void end_session(void *session) {
    VTDecompressionSessionInvalidate((VTDecompressionSessionRef)session);
    CFRelease((VTDecompressionSessionRef)session);
}

static void end_stuck_session(void *session) {
    end_session(session);
    atomic_fetch_sub(&stuck_sessions, 1);
}

void swb_vt_close(SwbVt *v) {
    if (!v)
        return;
    if (v->stuck) /* When the sample ends, if it does. */
        dispatch_async_f(v->queue, (void *)v->session, end_stuck_session);
    else if (v->session)
        end_session((void *)v->session);
    if (v->queue)
        dispatch_release(v->queue);
    if (v->format)
        CFRelease(v->format);
    free(v);
}

int swb_vt_image_info(const SwbVtImage *image, SwbVtImageInfo *out) {
    if (!out)
        return SWB_VT_INVALID;
    memset(out, 0, sizeof *out);
    if (!image || !image->buffer)
        return SWB_VT_INVALID;
    const struct layout *layout = layout_of(image->buffer);
    if (!layout)
        return SWB_VT_FORMAT;
    const size_t width = CVPixelBufferGetWidth(image->buffer);
    const size_t height = CVPixelBufferGetHeight(image->buffer);
    if (width == 0 || height == 0 || width > INT32_MAX / 4 || height > INT32_MAX / 4)
        return SWB_VT_FORMAT;
    out->width = (int)width;
    out->height = (int)height;
    out->chroma = layout->chroma;
    out->full_range = layout->full_range;
    out->matrix = 2;
    /* Its replacement needs macOS 12, and the application runs on 11. */
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    const CFTypeRef matrix =
        CVBufferGetAttachment(image->buffer, kCVImageBufferYCbCrMatrixKey, NULL);
#pragma clang diagnostic pop
    if (matrix && CFGetTypeID(matrix) == CFStringGetTypeID())
        out->matrix = CVYCbCrMatrixGetIntegerCodePointForString((CFStringRef)matrix);
    return SWB_VT_OK;
}

int swb_vt_image_copy(const SwbVtImage *image, int component, uint8_t *dst, size_t len) {
    SwbVtImageInfo info;
    const int known = swb_vt_image_info(image, &info);
    if (known != SWB_VT_OK)
        return known;
    const struct layout *layout = layout_of(image->buffer);
    if (!layout || !dst || component < 0 || component > 2)
        return SWB_VT_INVALID;
    const int half_width = component > 0 && info.chroma != SWB_VT_FULL;
    const int half_height = component > 0 && info.chroma == SWB_VT_HALF;
    const size_t samples = half_width ? ((size_t)info.width + 1) / 2 : (size_t)info.width;
    const size_t rows = half_height ? ((size_t)info.height + 1) / 2 : (size_t)info.height;
    const size_t bytes = layout->bits > 8 ? 2 : 1;
    if (rows > len / samples)
        return SWB_VT_INVALID;
    const size_t plane = component > 0 ? 1 : 0;
    const size_t step = component > 0 ? 2 : 1;
    const size_t first = component == 2 ? 1 : 0;
    if (CVPixelBufferLockBaseAddress(image->buffer, kCVPixelBufferLock_ReadOnly) != kCVReturnSuccess)
        return SWB_VT_FORMAT;
    const uint8_t *base = CVPixelBufferGetBaseAddressOfPlane(image->buffer, plane);
    const size_t stride = CVPixelBufferGetBytesPerRowOfPlane(image->buffer, plane);
    int r = SWB_VT_OK;
    if (!base || CVPixelBufferGetPlaneCount(image->buffer) != 2 || stride < samples * bytes * step ||
        CVPixelBufferGetHeightOfPlane(image->buffer, plane) < rows)
        r = SWB_VT_FORMAT;
    for (size_t y = 0; r == SWB_VT_OK && y < rows; y++) {
        uint8_t *to = dst + y * samples;
        if (bytes == 1) {
            const uint8_t *from = base + y * stride + first;
            for (size_t x = 0; x < samples; x++)
                to[x] = from[x * step];
        } else {
            const uint16_t *from = (const uint16_t *)(const void *)(base + y * stride) + first;
            for (size_t x = 0; x < samples; x++) {
                const unsigned value = (from[x * step] + 128u) >> 8;
                to[x] = (uint8_t)(value > 255 ? 255 : value);
            }
        }
    }
    CVPixelBufferUnlockBaseAddress(image->buffer, kCVPixelBufferLock_ReadOnly);
    return r;
}

void swb_vt_image_free(SwbVtImage *image) {
    if (!image)
        return;
    CVPixelBufferRelease(image->buffer);
    free(image);
}
