/* The narrow C API between swb and FFmpeg (ADR 0047 section 4).
 *
 * Rust sees only opaque handles, structs of plain integers and the
 * callbacks below. No FFmpeg struct or enum value crosses the boundary:
 * colors, kinds and errors are swb's own values, so a change of FFmpeg's
 * layouts needs no change in Rust. Times are in microseconds; SWB_NO_TS
 * means "unknown".
 *
 * Threads: each handle is used by one thread at a time. A packet can move
 * from the demuxer's thread to a decoder's thread. The log callback runs on
 * any thread, also FFmpeg's own decode threads.
 *
 * Every function checks the arguments that come from Rust (null handles,
 * stream indices, sizes, strides) and every value from FFmpeg before it
 * uses it.
 *
 * This file is swb's own (MIT). It includes FFmpeg's headers; a binary that
 * links FFmpeg has the obligations of ADR 0047 section 2.
 */
#ifndef SWB_FFMPEG_H
#define SWB_FFMPEG_H

#include <stddef.h>
#include <stdint.h>

/* Results besides FFmpeg's negative error codes. */
#define SWB_OK 0
#define SWB_EOF 1
#define SWB_AGAIN 2

/* The `offset` of a seek callback that asks for the size. */
#define SWB_SEEK_SIZE (-1)
/* An unknown time. */
#define SWB_NO_TS INT64_MIN

/* Read up to `size` bytes into `buf`. Returns the count (at most `size`), 0
 * at the end of the resource, or a negative value on error or
 * cancellation. */
typedef int (*swb_read_fn)(void *opaque, uint8_t *buf, int size);
/* Seek to the absolute byte offset `offset`, or, with `offset` ==
 * SWB_SEEK_SIZE, return the size of the resource. Returns the new offset
 * (or the size), or a negative value when it cannot. */
typedef int64_t (*swb_seek_fn)(void *opaque, int64_t offset);
/* Log sink: one formatted line of FFmpeg's log (AV_LOG_* level). */
typedef void (*swb_log_fn)(int level, const char *line);

typedef struct SwbDemuxer SwbDemuxer;
typedef struct SwbPacket SwbPacket;
typedef struct SwbDecoder SwbDecoder;
typedef struct SwbFrame SwbFrame;
typedef struct SwbScaler SwbScaler;
typedef struct SwbResampler SwbResampler;

/* Strings of the library (swb_ffmpeg_string). */
enum {
    SWB_STR_VERSION = 0,       /* av_version_info() */
    SWB_STR_CONFIGURATION = 1, /* avcodec_configuration() */
    SWB_STR_LICENSE_AVCODEC = 2,
    SWB_STR_LICENSE_AVFORMAT = 3,
    SWB_STR_LICENSE_AVUTIL = 4,
    SWB_STR_LICENSE_SWSCALE = 5,
    SWB_STR_LICENSE_SWRESAMPLE = 6
};

enum { SWB_MEDIA_OTHER = 0, SWB_MEDIA_VIDEO = 1, SWB_MEDIA_AUDIO = 2 };

/* The YCbCr matrix of a tag (AVColorSpace mapped to swb's values). */
enum {
    SWB_MATRIX_UNSPECIFIED = 0,
    SWB_MATRIX_BT709 = 1,
    SWB_MATRIX_BT601 = 2, /* BT.470BG and SMPTE 170M */
    SWB_MATRIX_RGB = 3,
    SWB_MATRIX_OTHER = 4  /* BT.2020, SMPTE 240M, FCC, YCgCo, ... */
};

/* The range of a tag. */
enum { SWB_RANGE_UNSPECIFIED = 0, SWB_RANGE_LIMITED = 1, SWB_RANGE_FULL = 2 };

typedef struct {
    int max_streams;          /* refuse files with more streams */
    int64_t probe_bytes;      /* bytes read to find the streams */
    int64_t max_analyze_us;   /* media time read to find the streams */
} SwbDemuxerLimits;

typedef struct {
    int64_t duration_us;      /* SWB_NO_TS when unknown */
    int64_t start_us;         /* SWB_NO_TS when unknown */
    int stream_count;
    int seekable;             /* the byte source can seek */
    char format_name[64];
} SwbFormatInfo;

typedef struct {
    int kind;                 /* SWB_MEDIA_* */
    int has_decoder;          /* this build has a decoder for the codec */
    char codec_name[32];      /* avcodec_get_name() */
    char profile_name[32];    /* avcodec_profile_name(), or "" */
    int profile, level;       /* the codec's values, or < 0 when unknown */
    /* video */
    int width, height;
    int sar_num, sar_den;     /* sample aspect ratio, 0/1 when unknown */
    int32_t display_matrix[4]; /* a, b, c, d of the display matrix, 0 without one */
    int matrix, range;        /* SWB_MATRIX_*, SWB_RANGE_* */
    int color_space_raw;      /* the AVColorSpace value, for logs */
    char pixel_format[32];    /* av_get_pix_fmt_name(), or "" */
    int frame_rate_num, frame_rate_den;
    /* audio */
    int sample_rate, channels;
    char sample_format[16];   /* av_get_sample_fmt_name(), or "" */
    int64_t start_us, duration_us;
} SwbStreamInfo;

typedef struct {
    int stream;
    int key;
    int64_t pts_us, dts_us, duration_us; /* SWB_NO_TS when unknown */
    int size;
    int discard;              /* its frames are decoded and not shown (an edit list) */
} SwbPacketInfo;

typedef struct {
    int width, height;
    int matrix, range;        /* the frame's tags: SWB_MATRIX_*, SWB_RANGE_* */
    int has_alpha;
    char pixel_format[32];
    int64_t pts_us;           /* best effort timestamp, SWB_NO_TS when unknown */
    int64_t duration_us;
} SwbVideoFrameInfo;

typedef struct {
    int samples;              /* per channel */
    int sample_rate, channels;
    int64_t pts_us;
} SwbAudioFrameInfo;

/* Sets the log sink and level, and the largest single allocation
 * (av_max_alloc). Process-wide: call once, before any other function. */
void swb_ffmpeg_init(swb_log_fn log, int level, size_t max_alloc);
/* Copies a string of the library (SWB_STR_*) into `buf` with a NUL.
 * Returns its length (without the NUL; it may exceed `len - 1`, then the
 * copy is cut), or -1 for an unknown `which`. */
int swb_ffmpeg_string(int which, char *buf, size_t len);

/* Opens a demuxer that reads through `read` and `seek` (`seek` NULL: the
 * source cannot seek). FFmpeg never opens a file or a second resource. On
 * failure `err` holds a message. */
int swb_demuxer_open(void *opaque, swb_read_fn read, swb_seek_fn seek,
                     const SwbDemuxerLimits *limits, SwbDemuxer **out,
                     char *err, size_t err_len);
int swb_demuxer_info(const SwbDemuxer *d, SwbFormatInfo *out);
int swb_demuxer_stream_info(const SwbDemuxer *d, int stream, SwbStreamInfo *out);
/* Reads only the packets of `video` and `audio` (each a stream index or
 * -1); the demuxer discards the other streams. */
/* The configuration of a stream's decoder that the container has (`avcC`, `hvcC`, ...), or NULL. It
 * lives as long as the demuxer. */
const uint8_t *swb_demuxer_config(const SwbDemuxer *d, int stream, size_t *size);
int swb_demuxer_select(SwbDemuxer *d, int video, int audio);
/* SWB_OK with *out set, SWB_EOF, or a negative error. */
int swb_demuxer_read(SwbDemuxer *d, SwbPacket **out);
/* Seeks so that the next packet of `stream` is the key frame at or before
 * `target_us`. */
int swb_demuxer_seek(SwbDemuxer *d, int stream, int64_t target_us);
/* For tests: asks the demuxer's context to open a second resource. Returns
 * a negative error when it refuses (it always should). */
int swb_demuxer_try_io_open(const SwbDemuxer *d);
void swb_demuxer_close(SwbDemuxer *d);

int swb_packet_info(const SwbPacket *p, SwbPacketInfo *out);
/* The compressed bytes of `p`, valid until it is freed; NULL (and `*size` 0)
 * for an empty packet. */
const uint8_t *swb_packet_data(const SwbPacket *p, size_t *size);
void swb_packet_free(SwbPacket *p);

/* A decoder for `stream`, with `threads` threads (frame and slice threads;
 * 0 is FFmpeg's choice) and at most `max_pixels` pixels per frame. */
int swb_decoder_open(const SwbDemuxer *d, int stream, int threads,
                     int64_t max_pixels, SwbDecoder **out,
                     char *err, size_t err_len);
/* `p` NULL drains. Does not take ownership of `p`. SWB_OK, SWB_AGAIN
 * (receive frames first, then send `p` again), SWB_EOF (drained), or an
 * error. */
int swb_decoder_send(SwbDecoder *dec, const SwbPacket *p);
/* SWB_OK with *out set, SWB_AGAIN (send more), SWB_EOF, or an error. */
int swb_decoder_receive(SwbDecoder *dec, SwbFrame **out);
void swb_decoder_flush(SwbDecoder *dec);
void swb_decoder_close(SwbDecoder *dec);

/* Decoders and packets without a demuxer, for Media Source Extensions (ADR
 * 0048 section 6): swb's own byte stream parser gives the codec
 * configuration and the coded frames. */

/* The codecs of swb_decoder_open_config. */
enum { SWB_CODEC_H264 = 1, SWB_CODEC_AAC = 2 };
/* The most bytes of a codec configuration (ADR 0048 section 8). */
#define SWB_MAX_CONFIG_BYTES (64 * 1024)
/* The most bytes of a packet that swb_packet_new makes (the packet bound
 * of the pipeline, ADR 0047 section 6). */
#define SWB_MAX_PACKET_BYTES (16 * 1024 * 1024)
/* The most threads of a decoder. */
#define SWB_MAX_DECODE_THREADS 64

/* A decoder for `codec` (SWB_CODEC_*) from its configuration bytes: the
 * payload of the `avcC` box for H.264, the AudioSpecificConfig of the
 * `esds` box for AAC (1 to SWB_MAX_CONFIG_BYTES bytes, copied). Packets and
 * frames have times in 1/`timescale` seconds (`timescale` > 0); `threads`
 * (0 to SWB_MAX_DECODE_THREADS; 0 is FFmpeg's choice) and `max_pixels`
 * (>= 0; 0 is no limit) as for swb_decoder_open. On failure `err` holds a
 * message. */
int swb_decoder_open_config(int codec, const uint8_t *config, int config_len, int timescale,
                            int threads, int64_t max_pixels, SwbDecoder **out, char *err,
                            size_t err_len);
/* A packet of stream 0 with a copy of `size` bytes of `data` (1 to
 * SWB_MAX_PACKET_BYTES: an empty packet would drain a decoder). `pts` and
 * `dts` are in 1/`timescale` seconds (`timescale` > 0) or SWB_NO_TS;
 * `duration` >= 0 (0: unknown); `key` 0 or 1. */
int swb_packet_new(const uint8_t *data, int size, int64_t pts, int64_t dts, int64_t duration,
                   int key, int timescale, SwbPacket **out);

int swb_frame_video_info(const SwbFrame *f, SwbVideoFrameInfo *out);

/* The chroma planes of swb_frame_from_planes. */
enum {
    SWB_CHROMA_NONE = 0,       /* one plane: gray, a 4:2:0 frame without color */
    SWB_CHROMA_HALF = 1,       /* 4:2:0 */
    SWB_CHROMA_HALF_WIDTH = 2, /* 4:2:2 */
    SWB_CHROMA_FULL = 3,       /* 4:4:4 */
    SWB_CHROMA_RGB = 4         /* planes G, B, R */
};
/* A video frame with a copy of the planes of a picture that another decoder
 * made (AV1, ADR 0207). `bits` is 8, 10 or 12; above 8 a sample is two bytes
 * in the order of the machine. `planes`, `strides` and `lens` (bytes) have 1
 * entry for SWB_CHROMA_NONE, else 3. The frame has no color tags or times. */
int swb_frame_from_planes(int width, int height, int chroma, int bits,
                          const uint8_t *const *planes, const size_t *strides,
                          const size_t *lens, SwbFrame **out);
int swb_frame_audio_info(const SwbFrame *f, SwbAudioFrameInfo *out);
void swb_frame_free(SwbFrame *f);

SwbScaler *swb_scaler_new(void);
/* Converts (and scales) a video frame to RGBA with alpha 255 into `dst`
 * (`dst_h` rows of `dst_stride` bytes, `dst_len` bytes in all). `matrix` is
 * SWB_MATRIX_BT601 or SWB_MATRIX_BT709, `full_range` 0 or 1. For limited
 * range the Cb-to-B coefficient is capped at 2.0 (ADR 0047 section 9).
 * Bilinear, without accurate rounding or full chroma interpolation. */
int swb_scaler_rgba(SwbScaler *s, const SwbFrame *f, int matrix, int full_range,
                    int dst_w, int dst_h, uint8_t *dst, int dst_stride,
                    size_t dst_len);
void swb_scaler_free(SwbScaler *s);

/* A resampler to interleaved f32 at `out_rate` with `out_channels`. */
SwbResampler *swb_resampler_new(int out_rate, int out_channels);
/* Prepares for `f` (or for a flush when `f` is NULL) and returns the most
 * samples per channel that swb_resampler_f32 can write for it, or an
 * error. */
int swb_resampler_max_out(SwbResampler *r, const SwbFrame *f);
/* Converts `f` (NULL: the samples that the resampler still holds) into
 * `dst` (`dst_samples` samples per channel of room). Returns the samples
 * per channel written, or an error. */
int swb_resampler_f32(SwbResampler *r, const SwbFrame *f, float *dst, int dst_samples);
void swb_resampler_free(SwbResampler *r);

#endif
