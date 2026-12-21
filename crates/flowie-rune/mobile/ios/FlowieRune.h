#pragma once

#ifdef __cplusplus
extern "C" {
#endif

// Main thread only. RuneHostView transfers this owned (+1 retained) UIView to Swift ARC.
void *flowie_rune_create_view(void);

#ifdef __cplusplus
}
#endif
