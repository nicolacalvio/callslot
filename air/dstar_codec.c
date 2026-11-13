// SPDX-License-Identifier: GPL-2.0-or-later
/* Callslot's 8 kHz PCM interface to mbelib-neo's D-STAR AMBE 3600x2400. */

#include <stdint.h>
#include <stdlib.h>

#include "mbelib-neo/mbelib.h"

#if defined(_WIN32)
#define CS_API __declspec(dllexport)
#else
#define CS_API
#endif

typedef struct cs_dstar {
    mbe_ambe2400_encoder *encoder;
    mbe_parms enc_current;
    mbe_parms enc_previous;
    mbe_parms enc_unused;
    mbe_parms dec_current;
    mbe_parms dec_previous;
    mbe_parms dec_enhanced;
} cs_dstar;

CS_API void cs_dstar_reset(cs_dstar *codec) {
    mbe_ambe2400EncoderReset(codec->encoder);
    mbe_initMbeParms(&codec->enc_current, &codec->enc_previous, &codec->enc_unused);
    mbe_initMbeParms(&codec->dec_current, &codec->dec_previous, &codec->dec_enhanced);
}

CS_API cs_dstar *cs_dstar_new(void) {
    cs_dstar *codec = calloc(1, sizeof(*codec));
    if (!codec) {
        return NULL;
    }
    codec->encoder = mbe_ambe2400EncoderAlloc();
    if (!codec->encoder) {
        free(codec);
        return NULL;
    }
    cs_dstar_reset(codec);
    return codec;
}

CS_API void cs_dstar_free(cs_dstar *codec) {
    mbe_ambe2400EncoderFree(codec->encoder);
    free(codec);
}

CS_API int cs_dstar_encode(cs_dstar *codec, const int16_t pcm[160], uint8_t bytes[9]) {
    char bits[49];
    char frame[4][24];
    int status = mbe_encodeAmbe2400ParmsShort(codec->encoder, pcm, bits,
                                             &codec->enc_current, &codec->enc_previous);
    if (status < 0) {
        return status;
    }
    mbe_moveMbeParms(&codec->enc_current, &codec->enc_previous);
    status = mbe_encodeAmbe3600x2400Frame(bits, frame);
    if (status < 0) {
        return status;
    }
    return mbe_encodeDStarDVData(frame, bytes);
}

CS_API int cs_dstar_decode(cs_dstar *codec, const uint8_t bytes[9], int16_t pcm[160]) {
    char bits[49];
    char frame[4][24];
    int status = mbe_decodeDStarDVData(bytes, frame);
    if (status < 0) {
        return status;
    }
    return mbe_processAmbe3600x2400Frame(pcm, NULL, frame, bits,
                                        &codec->dec_current, &codec->dec_previous,
                                        &codec->dec_enhanced);
}
