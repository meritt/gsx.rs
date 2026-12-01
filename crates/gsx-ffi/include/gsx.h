#ifndef GSX_H
#define GSX_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define GSX_MEDIA_ID_PATTERN "^[A-Za-z0-9][A-Za-z0-9._:\\-]{0,127}$"

#define GSX_MEDIA_NONE 0

#define GSX_MEDIA_IMAGE 1

#define GSX_MEDIA_VIDEO 2

#define GSX_MEDIA_GIF 3

#define GSX_MEDIA_AUDIO 4

#define GSX_PLACEMENT_NONE 0

#define GSX_PLACEMENT_POST 1

#define GSX_PLACEMENT_REEL 2

#define GSX_PLACEMENT_STORY 3

#define GSX_OVERFLOW_TRUNCATE 0

#define GSX_OVERFLOW_THREAD 1

#define GSX_FORMAT_IMAGE 0

#define GSX_FORMAT_GIF 1

#define GSX_FORMAT_VIDEO 2

#define GSX_FORMAT_AUDIO 3

#define GSX_MEDIA_ID_MAX_BYTES 128

#define GSX_MEDIA_GROUP_MIN 2

#define GSX_MEDIA_GROUP_MAX 64

typedef struct gsx_error gsx_error;

typedef struct gsx_output gsx_output;

typedef struct gsx_media_fact {
  const uint8_t *id;
  size_t id_len;
  uint32_t format;
  const uint8_t *alt;
  size_t alt_len;
  uint8_t spoiler;
  uint8_t inline_;
} gsx_media_fact;

typedef struct gsx_facts {
  uint32_t media;
  size_t media_count;
  uint32_t placement;
  const uint8_t *title;
  size_t title_len;
  const uint8_t *target_url;
  size_t target_url_len;
  int64_t max_characters;
  int64_t characters_reserved_per_url;
  int64_t caption_limit;
  int64_t description_limit;
  uint8_t entities_allowed;
  const struct gsx_media_fact *items;
  size_t items_len;
  int64_t hashtag_limit;
  const uint8_t *spoiler_text;
  size_t spoiler_text_len;
  uint32_t overflow;
} gsx_facts;

typedef struct gsx_media {
  const uint8_t *id;
  size_t id_len;
  const uint8_t *cover;
  size_t cover_len;
} gsx_media;

#ifdef __cplusplus
extern "C" {
#endif // __cplusplus

struct gsx_facts gsx_facts_default(void);

struct gsx_output *gsx_parse(const uint8_t *text,
                             size_t len,
                             const struct gsx_media *media,
                             size_t media_len,
                             struct gsx_error **error);

struct gsx_output *gsx_serialize(const uint8_t *text,
                                 size_t len,
                                 const struct gsx_media *media,
                                 size_t media_len,
                                 struct gsx_error **error);

struct gsx_output *gsx_project(const uint8_t *text,
                               size_t len,
                               const struct gsx_media *media,
                               size_t media_len,
                               const uint8_t *target,
                               size_t target_len,
                               const struct gsx_facts *facts,
                               struct gsx_error **error);

size_t gsx_fact_max_items(void);

struct gsx_output *gsx_targets(struct gsx_error **error);

bool gsx_is_media_id(const uint8_t *id, size_t len);

size_t gsx_media_id_max_bytes(void);

size_t gsx_media_group_min(void);

size_t gsx_media_group_max(void);

const char *gsx_media_id_pattern(void);

const char *gsx_output_json(const struct gsx_output *output, size_t *len);

void gsx_output_free(struct gsx_output *output);

const char *gsx_error_message(const struct gsx_error *error);

void gsx_error_free(struct gsx_error *error);

const char *gsx_version(void);

#ifdef __cplusplus
}  // extern "C"
#endif  // __cplusplus

#endif  /* GSX_H */
