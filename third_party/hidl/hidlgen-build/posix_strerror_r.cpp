#include <cstring>

extern "C" int posix_strerror_r(int errnum, char* buf, size_t buflen) {
    const char* message = std::strerror(errnum);
    if (buflen == 0) {
        return 0;
    }
    std::strncpy(buf, message, buflen - 1);
    buf[buflen - 1] = '\0';
    return 0;
}
