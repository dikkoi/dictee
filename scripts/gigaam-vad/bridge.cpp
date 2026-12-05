#include "engine/framework/core/execution_context.h"
#include "engine/models/gigaam_asr/vad.h"

#include <algorithm>
#include <cmath>
#include <filesystem>
#include <memory>
#include <vector>

using engine::core::ExecutionContext;
using engine::models::gigaam_asr::GigaAMVad;
using engine::models::gigaam_asr::GigaAMVadOptions;
using engine::models::gigaam_asr::try_load_gigaam_vad_assets;

struct Span {
    size_t start;
    size_t end;
};

struct Detector {
    ExecutionContext execution;
    GigaAMVad vad;
    std::vector<Span> spans;

    explicit Detector(const std::filesystem::path & path)
        : execution(engine::core::BackendConfig{}),
          vad(try_load_gigaam_vad_assets(path), execution) {}
};

extern "C" __declspec(dllexport) Detector * dictee_vad_open(const wchar_t * path) noexcept {
    try {
        return new Detector(std::filesystem::path(path));
    } catch (...) {
        return nullptr;
    }
}

extern "C" __declspec(dllexport) void dictee_vad_close(Detector * detector) noexcept {
    delete detector;
}

extern "C" __declspec(dllexport) int dictee_vad_score(
    Detector * detector, const float * samples, size_t len, float * scores, size_t capacity) noexcept {
    try {
        const auto values = detector->vad.speech_probabilities(std::vector<float>(samples, samples + len), 1);
        if (values.size() > capacity) return -1;
        std::copy(values.begin(), values.end(), scores);
        return static_cast<int>(values.size());
    } catch (...) {
        return -1;
    }
}

extern "C" __declspec(dllexport) int dictee_vad_segments(
    Detector * detector, const float * samples, size_t len, const Span ** spans) noexcept {
    try {
        detector->spans.clear();
        const GigaAMVadOptions options;
        for (const auto & [start, end] : detector->vad.segments(
                 std::vector<float>(samples, samples + len), options, 1)) {
            const auto first = std::min(len, static_cast<size_t>(std::llround(start * 16000)));
            const auto last = std::min(len, static_cast<size_t>(std::llround(end * 16000)));
            if (first < last) detector->spans.push_back({first, last});
        }
        *spans = detector->spans.data();
        return static_cast<int>(detector->spans.size());
    } catch (...) {
        return -1;
    }
}
