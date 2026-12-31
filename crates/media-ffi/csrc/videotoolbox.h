/* HEVC video through VideoToolbox, the decoders of macOS (ADR 0209). Private to swb-media-ffi:
 * src/videotoolbox.rs declares the same functions. */

#ifndef SWB_VIDEOTOOLBOX_H
#define SWB_VIDEOTOOLBOX_H

#include <stddef.h>
#include <stdint.h>

/* Results that are not an OSStatus of the system (those are other negative numbers). */
#define SWB_VT_OK 0
#define SWB_VT_INVALID 1  /* an argument that no caller may pass */
#define SWB_VT_MEMORY 2   /* no memory */
#define SWB_VT_LOST 3     /* the session is gone: open a new one, go on at a key frame */
#define SWB_VT_FORMAT 4   /* pictures in a format that was not asked for */
#define SWB_VT_STUCK 5    /* no answer in time: the session is of no use any more */

/* So many sessions without an answer: no more are opened until one ends. */
#define SWB_VT_MAX_STUCK 4

/* Subsampling of the chroma. */
#define SWB_VT_HALF 0       /* 4:2:0 */
#define SWB_VT_HALF_WIDTH 1 /* 4:2:2 */
#define SWB_VT_FULL 2       /* 4:4:4 */

typedef struct SwbVt SwbVt;
typedef struct SwbVtImage SwbVtImage;

typedef struct SwbVtImageInfo {
    int width;
    int height;
    int chroma;     /* SWB_VT_HALF, ... */
    int full_range; /* 0 or 1 */
    int matrix;     /* the code of ISO/IEC 23091-2; 2: unspecified */
} SwbVtImageInfo;

/* A decoder for the parameter sets `sets` (VPS, SPS and PPS without start codes or lengths), whose
 * samples have NAL units with a length of `length_size` bytes before each. `chroma` and `bits` are
 * those of the SPS. */
int swb_vt_open(const uint8_t *const *sets, const size_t *sizes, size_t count, int length_size,
                int chroma, int bits, SwbVt **out);
/* New parameter sets for the samples from now on; the decoded pictures stay. SWB_VT_FORMAT: the
 * session cannot take them, and nothing changed. */
int swb_vt_update(SwbVt *v, const uint8_t *const *sets, const size_t *sizes, size_t count,
                  int length_size);
/* Decodes one sample and waits for its picture, `timeout_ms` at most. `*out` is NULL when the decoder
 * gives none. */
int swb_vt_decode(SwbVt *v, const uint8_t *data, size_t size, int timeout_ms, SwbVtImage **out);
void swb_vt_close(SwbVt *v);

int swb_vt_image_info(const SwbVtImage *image, SwbVtImageInfo *out);
/* Copies component 0 (Y), 1 (Cb) or 2 (Cr) without gaps between its rows into `dst` of `len` bytes,
 * one for each sample: 10 bits are rounded to 8. */
int swb_vt_image_copy(const SwbVtImage *image, int component, uint8_t *dst, size_t len);
void swb_vt_image_free(SwbVtImage *image);

#endif
