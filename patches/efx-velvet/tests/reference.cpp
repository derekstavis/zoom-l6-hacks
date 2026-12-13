// Host adapter for Velvet-Noise-Decorrelator-VST3 at a391a12a0b96b190a05cd7cefa25becf4f31660c.
#include "velvet/processor.h"
#include <cstdio>
#include <cstdlib>
#include <cstring>

int main(int argc, char** argv) {
    const bool stereo_input = argc > 1 && std::strcmp(argv[1], "--stereo") == 0;
    const int first_option = stereo_input ? 2 : 1;
    velvet::Processor processor;
    if (!processor.prepare(48000.0, 2))
        return 1;
    if (argc != first_option) {
        if (argc != first_option + 2 || std::strcmp(argv[first_option], "--amount") != 0)
            return 2;
        char* end;
        const char* value = argv[first_option + 1];
        // Panel edits are stored as float32 before reaching the DSP.
        const float amount = std::strtof(value, &end);
        if (end == value || *end || !(amount >= 0 && amount <= 1))
            return 2;
        velvet::Parameters parameters;
        parameters.amount = amount;
        if (!processor.setParameters(parameters))
            return 1;
    }

    float left[64], right[64], stereo[128];
    const float* inputs[] = {left, right};
    float* outputs[] = {left, right};
    const std::size_t channels = stereo_input ? 2 : 1;
    const std::size_t frame_bytes = channels * sizeof(float);
    while (const auto bytes = std::fread(stereo, 1, frame_bytes * 64, stdin)) {
        if (bytes % frame_bytes != 0)
            return 1;
        const auto count = bytes / frame_bytes;
        for (std::size_t i = 0; i < count; ++i) {
            left[i] = stereo[channels * i];
            right[i] = stereo_input ? stereo[2 * i + 1] : left[i];
        }
        processor.process(outputs, inputs, count);
        for (std::size_t i = 0; i < count; ++i) {
            stereo[2 * i] = left[i];
            stereo[2 * i + 1] = right[i];
        }
        if (std::fwrite(stereo, 2 * sizeof(float), count, stdout) != count)
            return 1;
    }
    return std::ferror(stdin) || std::fflush(stdout);
}
