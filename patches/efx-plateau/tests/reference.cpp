// Host adapter for PlateauNEVersio 4218b072e7420dd788cd3c98c36b3eba445f8886.
// Feed the original Dattorro engine 48 kHz floats at the L6max defaults.
#include <cstring>
#include <cstdio>
#include <cstdlib>
#include "Dattorro.hpp"

int main(int argc, char** argv) {
    const bool stereo = argc > 1 && std::strcmp(argv[1], "--stereo") == 0;
    const int first_option = stereo ? 2 : 1;
    float predelay_ms = 10;
    if (argc != first_option) {
        if (argc != first_option + 2 || std::strcmp(argv[first_option], "--predelay-ms") != 0)
            return 2;
        char* end;
        const char* value = argv[first_option + 1];
        predelay_ms = std::strtof(value, &end);
        if (end == value || *end || !(predelay_ms >= 0 && predelay_ms <= 190))
            return 2;
    }

    // Versio caps the tank at 32 kHz and initializes its LFOs and damping
    // filters for that rate. Configure each explicitly at the mixer's rate.
    constexpr double rate = 48000;
    Dattorro reverb(rate, 16, 1.2);
    auto& tank = reverb.tank;
    tank.maxSampleRate = rate;
    reverb.setSampleRate(rate);
    // Use the L6max predelay capacity. Versio's 192010-sample allocation
    // would overrun the 144000-sample rows in its SDRAM array.
    reverb.preDelay = InterpDelay(9121);
    if (count >= 50)
        return 2;
    for (auto* lfo : {&tank.lfo1, &tank.lfo2, &tank.lfo3, &tank.lfo4})
        lfo->setSamplerate(rate);
    for (auto* dc : {&reverb.leftInputDCBlock, &reverb.rightInputDCBlock,
                     &tank.leftOutDCBlock, &tank.rightOutDCBlock}) {
        // Changing sample rate alone leaves the cached DC coefficients intact.
        dc->setCutoffFreq(0);
        dc->setCutoffFreq(20);
    }
    tank.leftHighCutFilter.setSampleRate(rate);
    tank.rightHighCutFilter.setSampleRate(rate);
    tank.leftLowCutFilter.setSampleRate(rate);
    tank.rightLowCutFilter.setSampleRate(rate);

    reverb.setInputFilterLowCutoffPitch(0);
    reverb.setInputFilterHighCutoffPitch(10);
    reverb.enableInputDiffusion(true);
    reverb.setTimeScale(1);
    reverb.setPreDelay(static_cast<double>(predelay_ms) / 1000);
    reverb.setDecay(0.85f);
    reverb.setTankDiffusion(0.7 * 0.75);
    tank.setHighCutFrequency(6500);
    tank.setLowCutFrequency(80);
    reverb.setTankModSpeed(1);
    reverb.setTankModShape(0.5);
    reverb.setTankModDepth(8 / (tank.lfoMaxExcursion * tank.sampleRateScale));
    // Use cleared SDRAM after the board's initialization mute.
    hold = 1;
    float input[2];
    const std::size_t channels = stereo ? 2 : 1;
    while (const auto bytes = std::fread(input, 1, channels * sizeof(float), stdin)) {
        if (bytes != channels * sizeof(float))
            return 1;
        reverb.process(input[0], stereo ? input[1] : input[0]);
        float out[] = {float(reverb.getLeftOutput()), float(reverb.getRightOutput())};
        if (std::fwrite(out, sizeof(float), 2, stdout) != 2)
            return 1;
    }
    return std::ferror(stdin) || std::fflush(stdout);
}
