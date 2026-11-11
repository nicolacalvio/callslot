// SPDX-License-Identifier: GPL-2.0-or-later
/* Callslot glue around mbelib-neo for DMR AMBE+2 and P25 IMBE. */

#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#include "mbelib-neo/mbelib.h"

/*
 * DMR rate-33 interleave, MSB first. Interleaved bit 2i lands at
 * [row_high[i]][col_high[i]] and bit 2i+1 at [row_low[i]][col_low[i]].
 *
 * Copyright (C) 2010 DSD Author
 * GPG Key ID: 0x3F1D7FD0 (74EF 430D F7F2 0A48 FCE6  F630 FAA2 635D 3F1D 7FD0)
 *
 * Permission to use, copy, modify, and/or distribute this software for any
 * purpose with or without fee is hereby granted, provided that the above
 * copyright notice and this permission notice appear in all copies.
 *
 * THE SOFTWARE IS PROVIDED "AS IS" AND ISC DISCLAIMS ALL WARRANTIES WITH
 * REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY
 * AND FITNESS. IN NO EVENT SHALL ISC BE LIABLE FOR ANY SPECIAL, DIRECT,
 * INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM
 * LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE
 * OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
 * PERFORMANCE OF THIS SOFTWARE.
 */
static const unsigned char dmr_row_high[36] = {
    0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2, 0, 2,
};
static const unsigned char dmr_col_high[36] = {
    23, 10, 22, 9, 21, 8,  20, 7, 19, 6, 18, 5, 17, 4, 16, 3, 15, 2,
    14, 1,  13, 0, 12, 10, 11, 9, 10, 8, 9,  7, 8,  6, 7,  5, 6,  4,
};
static const unsigned char dmr_row_low[36] = {
    0, 2, 0, 2, 0, 2, 0, 2, 0, 3, 0, 3, 1, 3, 1, 3, 1, 3, 1, 3, 1, 3, 1, 3, 1, 3, 1, 3, 1, 3, 1, 3, 1, 3, 1, 3,
};
static const unsigned char dmr_col_low[36] = {
    5,  3, 4,  2, 3,  1, 2,  0, 1,  13, 0,  12, 22, 11, 21, 10, 20, 9,
    19, 8, 18, 7, 17, 6, 16, 5, 15, 4,  14, 3,  13, 2,  12, 1,  11, 0,
};

#if defined(_WIN32)
#define CS_API __declspec(dllexport)
#else
#define CS_API
#endif

typedef struct cs_vocoder {
    mbe_ambe2450_encoder* enc;
    mbe_parms enc_cur;
    mbe_parms enc_prev;
    mbe_parms enc_unused;
    mbe_parms dec_cur;
    mbe_parms dec_prev;
    mbe_parms dec_enh;
} cs_vocoder;

static void bytes_to_frame(const uint8_t bytes[9], char frame[4][24]) {
    memset(frame, 0, 4 * 24);
    for (int i = 0; i < 36; ++i) {
        int high = 2 * i;
        int low = high + 1;
        frame[dmr_row_high[i]][dmr_col_high[i]] =
            (char)((bytes[high >> 3] >> (7 - (high & 7))) & 1);
        frame[dmr_row_low[i]][dmr_col_low[i]] =
            (char)((bytes[low >> 3] >> (7 - (low & 7))) & 1);
    }
}

static void frame_to_bytes(const char frame[4][24], uint8_t bytes[9]) {
    memset(bytes, 0, 9);
    for (int i = 0; i < 36; ++i) {
        int high = 2 * i;
        int low = high + 1;
        if (frame[dmr_row_high[i]][dmr_col_high[i]] & 1) {
            bytes[high >> 3] |= (uint8_t)(0x80u >> (high & 7));
        }
        if (frame[dmr_row_low[i]][dmr_col_low[i]] & 1) {
            bytes[low >> 3] |= (uint8_t)(0x80u >> (low & 7));
        }
    }
}

static void init_parms(cs_vocoder* voc) {
    mbe_initMbeParms(&voc->enc_cur, &voc->enc_prev, &voc->enc_unused);
    mbe_initMbeParms(&voc->dec_cur, &voc->dec_prev, &voc->dec_enh);
}

CS_API cs_vocoder* cs_vocoder_new(void) {
    cs_vocoder* voc = (cs_vocoder*)calloc(1, sizeof(*voc));
    if (!voc) {
        return NULL;
    }
    voc->enc = mbe_ambe2450EncoderAlloc();
    if (!voc->enc) {
        free(voc);
        return NULL;
    }
    init_parms(voc);
    return voc;
}

CS_API void cs_vocoder_free(cs_vocoder* voc) {
    if (!voc) {
        return;
    }
    mbe_ambe2450EncoderFree(voc->enc);
    free(voc);
}

CS_API void cs_vocoder_reset(cs_vocoder* voc) {
    if (!voc) {
        return;
    }
    mbe_ambe2450EncoderReset(voc->enc);
    init_parms(voc);
}

CS_API const char* cs_mbe_version(void) { return mbe_versionString(); }

static int encode_ambe2450_bits(cs_vocoder* voc, const int16_t pcm[160], char bits[49]) {
    int status = mbe_encodeAmbe2450ParmsShort(voc->enc, pcm, bits, &voc->enc_cur, &voc->enc_prev);
    mbe_moveMbeParms(&voc->enc_cur, &voc->enc_prev);
    return status;
}

CS_API int cs_encode(cs_vocoder* voc, const int16_t pcm[160], uint8_t ambe[9]) {
    char bits[49];
    char frame[4][24];
    if (!voc || !pcm || !ambe) {
        return -1;
    }
    int status = encode_ambe2450_bits(voc, pcm, bits);
    if (status < 0) {
        return status;
    }
    status = mbe_encodeAmbe3600x2450Frame(bits, frame);
    if (status < 0) {
        return status;
    }
    frame_to_bytes(frame, ambe);
    return 0;
}

CS_API int cs_decode(cs_vocoder* voc, const uint8_t ambe[9], int16_t pcm[160]) {
    char frame[4][24];
    char bits[49];
    if (!voc || !ambe || !pcm) {
        return -1;
    }
    bytes_to_frame(ambe, frame);
    return mbe_processAmbe3600x2450Frame(pcm, NULL, frame, bits, &voc->dec_cur, &voc->dec_prev, &voc->dec_enh);
}

/* One byte per AMBE2450 parameter bit, in mbelib-neo ambe_d[49] order. */
CS_API int cs_encode_raw(cs_vocoder* voc, const int16_t pcm[160], uint8_t bits[49]) {
    if (!voc || !pcm || !bits) {
        return MBE_STATUS_INVALID_ARGUMENT;
    }
    return encode_ambe2450_bits(voc, pcm, (char*)bits);
}

CS_API int cs_decode_raw(cs_vocoder* voc, const uint8_t bits[49], int16_t pcm[160]) {
    if (!voc || !bits || !pcm) {
        return MBE_STATUS_INVALID_ARGUMENT;
    }
    return mbe_processAmbe2450Data(pcm, NULL, (const char*)bits, &voc->dec_cur, &voc->dec_prev, &voc->dec_enh);
}

typedef struct cs_imbe_vocoder {
    mbe_imbe4400_encoder* enc;
    mbe_parms enc_cur;
    mbe_parms enc_prev;
    mbe_parms enc_unused;
    mbe_parms dec_cur;
    mbe_parms dec_prev;
    mbe_parms dec_enh;
} cs_imbe_vocoder;

static void init_imbe_parms(cs_imbe_vocoder* voc) {
    mbe_initMbeParms(&voc->enc_cur, &voc->enc_prev, &voc->enc_unused);
    mbe_initMbeParms(&voc->dec_cur, &voc->dec_prev, &voc->dec_enh);
}

CS_API cs_imbe_vocoder* cs_imbe_vocoder_new(void) {
    cs_imbe_vocoder* voc = (cs_imbe_vocoder*)calloc(1, sizeof(*voc));
    if (!voc) {
        return NULL;
    }
    voc->enc = mbe_imbe4400EncoderAlloc();
    if (!voc->enc) {
        free(voc);
        return NULL;
    }
    init_imbe_parms(voc);
    return voc;
}

CS_API void cs_imbe_vocoder_free(cs_imbe_vocoder* voc) {
    if (!voc) {
        return;
    }
    mbe_imbe4400EncoderFree(voc->enc);
    free(voc);
}

CS_API void cs_imbe_vocoder_reset(cs_imbe_vocoder* voc) {
    if (!voc) {
        return;
    }
    mbe_imbe4400EncoderReset(voc->enc);
    init_imbe_parms(voc);
}

/* P25 payloads carry the 88 parameter bits in order, MSB first, without FEC. */
CS_API int cs_imbe_encode(cs_imbe_vocoder* voc, const int16_t pcm[160], uint8_t imbe[11]) {
    char bits[88];
    if (!voc || !pcm || !imbe) {
        return MBE_STATUS_INVALID_ARGUMENT;
    }
    int status = mbe_encodeImbe4400ParmsShort(voc->enc, pcm, bits, &voc->enc_cur, &voc->enc_prev);
    if (status < 0) {
        return status;
    }
    mbe_moveMbeParms(&voc->enc_cur, &voc->enc_prev);
    memset(imbe, 0, 11);
    for (int i = 0; i < 88; ++i) {
        imbe[i >> 3] |= (uint8_t)((bits[i] & 1) << (7 - (i & 7)));
    }
    return 0;
}

CS_API int cs_imbe_decode(cs_imbe_vocoder* voc, const uint8_t imbe[11], int16_t pcm[160]) {
    char bits[88];
    if (!voc || !imbe || !pcm) {
        return MBE_STATUS_INVALID_ARGUMENT;
    }
    for (int i = 0; i < 88; ++i) {
        bits[i] = (char)((imbe[i >> 3] >> (7 - (i & 7))) & 1);
    }
    return mbe_processImbe4400Data(pcm, NULL, bits, &voc->dec_cur, &voc->dec_prev, &voc->dec_enh);
}
