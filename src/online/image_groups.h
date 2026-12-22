#ifndef ONLINE_IMAGE_GROUPS_H
#define ONLINE_IMAGE_GROUPS_H

#include <stdint.h>

/**
 * @file
 * What the engine needs to know about the images of the original game when it runs without them, on the server.
 */

#define NUM_IMAGE_GROUPS 255

typedef struct {
    uint16_t first_image_id;
    uint16_t width; /**< Of the first image */
    uint16_t height;
} image_group_info;

/** Index is a GROUP_*, see core/image_group.h */
extern const image_group_info IMAGE_GROUPS[NUM_IMAGE_GROUPS];

#endif // ONLINE_IMAGE_GROUPS_H
