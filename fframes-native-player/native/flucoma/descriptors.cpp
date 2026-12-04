// Adapter for the upstream real-time clients used by the offline CLI wrappers.
#include <algorithm>
#include <array>
#include <cmath>
#include <flucoma/clients/rt/ChromaClient.hpp>
#include <flucoma/clients/rt/MFCCClient.hpp>
#include <flucoma/clients/rt/SpectralShapeClient.hpp>
#include <vector>

namespace {
using namespace fluid;
using namespace fluid::client;
constexpr int hop = 256, window = 1024;
template <class Client, int width, int fftIndex> struct Descriptor {
  ParameterSet<typename Client::ParamDescType> params{
      Client::getParameterDescriptors(), FluidDefaultAllocator()};
  Client client;
  std::array<float, width> frame{};
  std::vector<HostVector<float>> output;
  Descriptor(FluidContext &c, double sr) : client(params, c) {
    params.template get<fftIndex>().setHop(hop);
    client.sampleRate(sr);
    output.emplace_back(frame.data(), 0, width);
  }
  void step(std::vector<HostVector<float>> &in, FluidContext &ctx, bool keep,
            double *sums) {
    client.process(in, output, ctx);
    if (keep)
      for (int i = 0; i < width; ++i)
        sums[i] += frame[i];
  }
};
struct Clients {
  FluidContext ctx{hop, FluidDefaultAllocator()};
  Descriptor<mfcc::MFCCClient, 13, mfcc::kFFT> m;
  Descriptor<chroma::ChromaClient, 12, chroma::kFFT> c;
  Descriptor<spectralshape::SpectralShapeClient, 7, spectralshape::kFFT> s;
  Clients(double sr) : m(ctx, sr), c(ctx, sr), s(ctx, sr) {
    c.params.template get<chroma::kNorm>() = 1; // Sum normalization.
  }
  void run(const float *pcm, size_t length, double *sums) {
    m.client.reset(ctx);
    c.client.reset(ctx);
    s.client.reset(ctx);
    std::fill_n(sums, 32, 0.0);
    // Match FluidNRTClientWrapper's default half-window padding and discard its
    // latency hops.
    const size_t frames = length / hop + 1;
    std::array<float, hop> block{};
    std::vector<HostVector<float>> input;
    input.emplace_back(block.data(), 0, hop);
    for (size_t j = 0; j < frames + window / hop; ++j) {
      for (int k = 0; k < hop; ++k) {
        size_t t = j * hop + k;
        block[k] = t >= window / 2 && t - window / 2 < length
                       ? pcm[t - window / 2]
                       : 0.f;
      }
      const bool keep = j >= window / hop;
      m.step(input, ctx, keep, sums);
      c.step(input, ctx, keep, sums + 13);
      s.step(input, ctx, keep, sums + 25);
    }
    for (int k = 0; k < 32; ++k)
      sums[k] /= double(frames);
  }
};
} // namespace
extern "C" void *ff_fluid_create(double sr) noexcept {
  try {
    return new Clients(sr);
  } catch (...) {
    return nullptr;
  }
}
extern "C" void ff_fluid_destroy(void *p) noexcept {
  delete static_cast<Clients *>(p);
}
extern "C" bool ff_fluid_means(void *p, const float *pcm, size_t n,
                               double *out) noexcept {
  try {
    static_cast<Clients *>(p)->run(pcm, n, out);
    return true;
  } catch (...) {
    return false;
  }
}
