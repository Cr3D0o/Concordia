#ifndef CRETROHOSTTESTING_H
#define CRETROHOSTTESTING_H

#include <stddef.h>

int elvora_retro_test_shm(size_t bytes);
long elvora_retro_test_send(int socket, const void *data, size_t length, const int *descriptors, size_t count);

#endif
