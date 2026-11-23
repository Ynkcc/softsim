#include <android/log.h>
#include <cstdarg>
#include <cstdint>

extern "C" {

void __android_log_write_log_message(struct __android_log_message*) {}
void __android_log_set_logger(__android_logger_function) {}
void __android_log_logd_logger(const struct __android_log_message*) {}
void __android_log_set_aborter(__android_aborter_function) {}
void __android_log_call_aborter(const char*) {}
void __android_log_set_default_tag(const char*) {}

int __android_log_is_loggable(int prio, const char*, int default_prio) {
    return prio >= default_prio;
}

int __android_log_is_loggable_len(int prio, const char*, size_t, int default_prio) {
    return prio >= default_prio;
}

int32_t __android_log_set_minimum_priority(int32_t priority) { return priority; }
int32_t __android_log_get_minimum_priority(void) { return 0; }

int __android_log_write(int, const char*, const char*) { return 0; }
int __android_log_print(int, const char*, const char*, ...) { return 0; }
int __android_log_vprint(int, const char*, const char*, va_list) { return 0; }

}  // extern "C"
