#ifndef FIGURE_PHRASE_H
#define FIGURE_PHRASE_H

#include "figure/figure.h"

void figure_phrase_determine(figure *f);

int figure_phrase_play(figure *f);

/** @return The phrase that figure_phrase_determine() chose for the figure */
int figure_phrase_get(const figure *f);

#endif // FIGURE_PHRASE_H
