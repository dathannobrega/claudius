#include "geography.h"

#include <math.h>

// what the coordinates of the server cover
#define WEST -12.0
#define EAST 44.0
#define NORTH 57.0
#define SOUTH 22.5

// what the landmarks were measured in
#define PICTURE_WIDTH 2000.0
#define PICTURE_HEIGHT 1000.0

// in the pixels of the picture, with room for the images of the cities and their names
#define MARGIN_X 30.0f
#define MARGIN_TOP 36.0f
#define MARGIN_BOTTOM 32.0f
#define SMALLEST_DISTANCE 27.0f
#define SEPARATION_ROUNDS 60

#define NUM_LANDMARKS ((int) (sizeof(landmarks) / sizeof(landmarks[0])))
#define MAX_LANDMARKS 100
#define MAX_EQUATIONS (MAX_LANDMARKS + 3)
// how much the landmarks may be missed so that the rest stays smooth: they were measured by eye
#define SMOOTHING 0.02

static const struct {
    float longitude;
    float latitude;
    short x;
    short y;
} landmarks[] = {
    // the Atlantic
    { -9.27f, 43.0f, 15, 452 },    // Finisterre
    { -9.2f, 38.7f, 14, 680 },     // Lisbon
    { -8.95f, 37.02f, 25, 765 },   // Saint Vincent
    { -5.6f, 36.0f, 130, 798 },    // Gibraltar
    { -1.6f, 43.4f, 262, 437 },    // Bayonne
    { -4.75f, 48.35f, 160, 214 },  // Brittany
    { -1.6f, 49.65f, 256, 176 },   // Cotentin
    { -5.7f, 50.07f, 132, 160 },   // Land's End
    { 1.4f, 51.2f, 360, 122 },     // Dover
    { 1.75f, 52.6f, 370, 78 },     // East Anglia
    { -5.3f, 51.8f, 148, 100 },    // Wales
    { 4.1f, 51.95f, 447, 112 },    // the Rhine
    { 4.75f, 52.95f, 470, 62 },    // Frisia
    { 8.8f, 53.9f, 620, 35 },      // the Elbe
    { 14.3f, 53.9f, 835, 42 },     // the Oder
    { 18.9f, 54.35f, 1010, 20 },   // the Vistula
    // the west of the Mediterranean
    { -2.2f, 36.72f, 243, 775 },   // Cape Gata
    { -0.7f, 37.63f, 291, 742 },   // Cape Palos
    { 0.2f, 38.75f, 318, 685 },    // Cape Nao
    { 0.85f, 40.7f, 340, 577 },    // the Ebro
    { 3.3f, 42.3f, 416, 500 },     // Cape Creus
    { 4.6f, 43.4f, 440, 430 },     // the Rhone
    { 6.2f, 43.05f, 515, 451 },    // Toulon
    { 8.9f, 44.4f, 610, 384 },     // Genua
    { 9.4f, 43.0f, 635, 460 },     // Corsica, north
    { 9.2f, 41.38f, 627, 543 },    // Corsica, south
    { 9.2f, 41.25f, 632, 553 },    // Sardinia, north
    { 8.7f, 38.9f, 608, 672 },     // Sardinia, south
    { 2.95f, 39.6f, 410, 637 },    // Mallorca
    { 1.4f, 38.95f, 359, 670 },    // Ebusus
    { 3.05f, 36.78f, 420, 772 },   // Algiers
    { -2.95f, 35.3f, 222, 832 },   // Rusaddir
    { -5.8f, 35.78f, 120, 806 },   // Tingis
    { 9.85f, 37.33f, 657, 756 },   // Utica
    { 11.05f, 37.08f, 698, 765 },  // Cape Bon
    { 11.1f, 35.3f, 702, 820 },    // Ruspina
    { 10.1f, 33.9f, 663, 865 },    // Tacapae
    { 13.2f, 32.9f, 800, 908 },    // Oea
    { 15.2f, 32.35f, 872, 930 },   // Misrata
    // Italy and the Adriatic
    { 11.1f, 42.4f, 700, 490 },    // Argentario
    { 13.05f, 41.22f, 815, 579 },  // Circei
    { 14.3f, 40.8f, 857, 598 },    // Neapolis
    { 15.65f, 38.2f, 888, 714 },   // Messana
    { 12.45f, 38.0f, 760, 727 },   // Lilybaeum
    { 15.1f, 36.67f, 865, 776 },   // Cape Passero
    { 14.4f, 35.9f, 833, 804 },    // Melita
    { 17.1f, 39.0f, 940, 668 },    // Croton
    { 17.2f, 40.47f, 932, 594 },   // Tarentum
    { 18.38f, 39.8f, 993, 625 },   // Leuca
    { 16.2f, 41.85f, 903, 520 },   // Garganus
    { 13.55f, 43.6f, 804, 428 },   // Ancona
    { 12.35f, 45.4f, 752, 332 },   // the Venetian lagoon
    { 13.75f, 45.68f, 802, 316 },  // Tergeste
    { 13.9f, 44.8f, 820, 361 },    // Pola
    { 19.4f, 41.3f, 1036, 545 },   // Dyrrachium
    // Greece and the east
    { 22.48f, 36.4f, 1178, 796 },  // Taenarum
    { 24.03f, 37.65f, 1230, 738 }, // Sunium
    { 22.9f, 40.63f, 1168, 590 },  // Thessalonica
    { 26.2f, 40.05f, 1303, 600 },  // the Hellespont
    { 28.98f, 41.05f, 1437, 562 }, // the Bosporus
    { 23.55f, 35.5f, 1202, 825 },  // Crete, west
    { 26.3f, 35.2f, 1308, 834 },   // Crete, east
    { 28.0f, 36.2f, 1376, 795 },   // Rhodus
    { 32.3f, 34.9f, 1553, 838 },   // Cyprus, west
    { 34.55f, 35.68f, 1638, 815 }, // Cyprus, east
    { 36.15f, 36.7f, 1704, 773 },  // Alexandria of Issus
    { 27.5f, 42.5f, 1362, 485 },   // Burgas
    { 29.7f, 45.1f, 1418, 360 },   // the Danube
    { 30.5f, 46.1f, 1446, 318 },   // the Dniester
    { 31.5f, 46.6f, 1505, 279 },   // the Dnieper
    { 33.8f, 44.4f, 1606, 381 },   // Tauris
    { 36.5f, 45.35f, 1728, 337 },  // the Cimmerian Bosporus
    { 39.3f, 47.1f, 1825, 262 },   // the Tanais
    { 35.15f, 42.03f, 1660, 508 }, // Sinope
    { 39.7f, 41.0f, 1862, 565 },   // Trapezus
    { 41.6f, 41.65f, 1925, 520 },  // Colchis
    { 35.5f, 33.9f, 1692, 858 },   // Berytus
    { 34.95f, 32.82f, 1670, 893 }, // Mount Carmel
    { 34.45f, 31.5f, 1645, 935 },  // Gaza
    { 33.8f, 31.13f, 1620, 965 },  // Rhinocorura
    { 32.3f, 31.27f, 1560, 965 },  // Pelusium
    { 31.85f, 31.52f, 1540, 950 }, // the Nile, east
    { 29.9f, 31.2f, 1462, 957 },   // Alexandria
    { 29.0f, 30.85f, 1420, 971 },  // the gulf of the Arabs
    { 23.95f, 32.05f, 1200, 932 }, // Antipyrgos
    { 21.7f, 32.93f, 1115, 907 },  // Cyrene
    { 20.05f, 32.1f, 1056, 942 },  // Berenice
    { 19.2f, 30.3f, 1022, 990 }    // the great Syrtis
};

static struct {
    int is_ready;
    double weights[MAX_EQUATIONS][2];
} data;

/* A thin plate spline: the smoothest surface through some points, as if they bent a sheet of metal */

static double bend(double dx, double dy)
{
    double square = dx * dx + dy * dy;
    return square > 0 ? square * log(square) / 2 : 0;
}

static void solve(int count)
{
    static double matrix[MAX_EQUATIONS][MAX_EQUATIONS + 2];
    int size = count + 3;
    for (int i = 0; i < size; i++) {
        for (int j = 0; j < size + 2; j++) {
            matrix[i][j] = 0;
        }
    }
    for (int i = 0; i < count; i++) {
        for (int j = 0; j < count; j++) {
            matrix[i][j] = bend(landmarks[i].longitude - landmarks[j].longitude,
                landmarks[i].latitude - landmarks[j].latitude);
        }
        matrix[i][i] = SMOOTHING;
        matrix[i][count] = matrix[count][i] = 1;
        matrix[i][count + 1] = matrix[count + 1][i] = landmarks[i].longitude;
        matrix[i][count + 2] = matrix[count + 2][i] = landmarks[i].latitude;
        matrix[i][size] = landmarks[i].x / PICTURE_WIDTH * 1000;
        matrix[i][size + 1] = landmarks[i].y / PICTURE_HEIGHT * 1000;
    }
    for (int column = 0; column < size; column++) {
        int pivot = column;
        for (int i = column + 1; i < size; i++) {
            if (fabs(matrix[i][column]) > fabs(matrix[pivot][column])) {
                pivot = i;
            }
        }
        for (int j = 0; j < size + 2; j++) {
            double value = matrix[column][j];
            matrix[column][j] = matrix[pivot][j];
            matrix[pivot][j] = value;
        }
        for (int i = 0; i < size; i++) {
            if (i != column) {
                double factor = matrix[i][column] / matrix[column][column];
                for (int j = column; j < size + 2; j++) {
                    matrix[i][j] -= factor * matrix[column][j];
                }
            }
        }
    }
    for (int i = 0; i < size; i++) {
        data.weights[i][0] = matrix[i][size] / matrix[i][i];
        data.weights[i][1] = matrix[i][size + 1] / matrix[i][i];
    }
}

void online_geography_project(int x, int y, float *map_x, float *map_y)
{
    if (!data.is_ready) {
        data.is_ready = 1;
        solve(NUM_LANDMARKS);
    }
    double longitude = WEST + x * (EAST - WEST) / 1000;
    double latitude = NORTH - y * (NORTH - SOUTH) / 1000;
    double result[2];
    for (int axis = 0; axis < 2; axis++) {
        result[axis] = data.weights[NUM_LANDMARKS][axis] + data.weights[NUM_LANDMARKS + 1][axis] * longitude +
            data.weights[NUM_LANDMARKS + 2][axis] * latitude;
        for (int i = 0; i < NUM_LANDMARKS; i++) {
            result[axis] += data.weights[i][axis] *
                bend(longitude - landmarks[i].longitude, latitude - landmarks[i].latitude);
        }
    }
    *map_x = (float) result[0];
    *map_y = (float) result[1];
}

static float limit(float value, float min, float max)
{
    return value < min ? min : value > max ? max : value;
}

void online_geography_separate(float *map_x, float *map_y, int count)
{
    const float to_x = (float) PICTURE_WIDTH / 1000;
    const float to_y = (float) PICTURE_HEIGHT / 1000;
    for (int round = 0; round < SEPARATION_ROUNDS; round++) {
        int has_moved = 0;
        for (int i = 0; i < count; i++) {
            map_x[i] = limit(map_x[i], MARGIN_X / to_x, 1000 - MARGIN_X / to_x);
            map_y[i] = limit(map_y[i], MARGIN_TOP / to_y, 1000 - MARGIN_BOTTOM / to_y);
        }
        for (int i = 0; i < count; i++) {
            for (int j = i + 1; j < count; j++) {
                float dx = (map_x[j] - map_x[i]) * to_x;
                float dy = (map_y[j] - map_y[i]) * to_y;
                float distance = sqrtf(dx * dx + dy * dy);
                if (distance >= SMALLEST_DISTANCE) {
                    continue;
                }
                if (distance < 0.5f) {
                    dx = 1; // the same point: any direction will do
                    dy = 0;
                    distance = 1;
                }
                float push = (SMALLEST_DISTANCE - distance) / 2 / distance;
                map_x[i] -= dx * push / to_x;
                map_x[j] += dx * push / to_x;
                map_y[i] -= dy * push / to_y;
                map_y[j] += dy * push / to_y;
                has_moved = 1;
            }
        }
        if (!has_moved) {
            break;
        }
    }
}
