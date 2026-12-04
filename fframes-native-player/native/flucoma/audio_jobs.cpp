// Offline adapters for pinned FluCoMa clients. All buffers belong to one
// worker.
#define DefaultRange FFramesAudioJobDefaultRange
#include <cstdio>
#include <flucoma/clients/common/MemoryBufferAdaptor.hpp>
#include <flucoma/clients/nrt/NMFClient.hpp>
#include <flucoma/clients/nrt/NMFCrossClient.hpp>
#include <flucoma/clients/rt/AudioTransportClient.hpp>
#include <flucoma/clients/rt/HPSSClient.hpp>
#include <flucoma/clients/rt/NMFFilterClient.hpp>
#include <flucoma/clients/rt/NMFMorphClient.hpp>
#include <flucoma/clients/rt/SinesClient.hpp>
#include <flucoma/clients/rt/TransientClient.hpp>
#include <stdexcept>
using namespace fluid;
using namespace fluid::client;
namespace {
using Buffer = std::shared_ptr<MemoryBufferAdaptor>;
Buffer buffer(int n, double sr, const float *data = nullptr) {
  auto b = std::make_shared<MemoryBufferAdaptor>(1, 1, sr);
  b->resize(n, 1, sr);
  if (data)
    std::copy_n(data, n, b->samps(0).begin());
  return b;
}
template <class Client, class F> void run(F setup) {
  FluidContext c;
  ParameterSet<typename Client::ParamDescType> p{
      Client::getParameterDescriptors(), FluidDefaultAllocator()};
  setup(p);
  Client client(p, c);
  auto r = client.template process<float>(c);
  if (!r.ok())
    throw std::runtime_error(r.message());
}
// Drive upstream real-time clients offline, including their latency flush.
template <class C, class F>
void stream(F setup, const float *x, int n, int sr, int outputs, float *dst) {
  constexpr int hop = 256;
  FluidContext c(hop, FluidDefaultAllocator());
  ParameterSet<typename C::ParamDescType> p{C::getParameterDescriptors(),
                                            FluidDefaultAllocator()};
  setup(p);
  C client(p, c);
  client.sampleRate(sr);
  int latency = static_cast<int>(client.latency());
  int count = static_cast<int>(client.audioChannelsOut());
  if (count < outputs)
    throw std::runtime_error("Too few client channels");
  std::vector<float> in(hop), out(count * hop);
  std::vector<HostVector<float>> ins, outs;
  ins.emplace_back(in.data(), 0, hop);
  for (int j = 0; j < count; j++)
    outs.emplace_back(out.data() + j * hop, 0, hop);
  for (int t = 0; t < n + latency; t += hop) {
    std::fill(in.begin(), in.end(), 0);
    std::fill(out.begin(), out.end(), 0);
    if (t < n)
      std::copy_n(x + t, std::min(n - t, hop), in.begin());
    client.template process<float>(ins, outs, c);
    for (int k = 0; k < hop; k++) {
      int at = t + k - latency;
      if (at >= 0 && at < n) {
        for (int j = 0; j < outputs; j++)
          dst[j * n + at] = out[j * hop + k];
      }
    }
  }
}
} // namespace
extern "C" bool ff_audio_job(int op, const float *x, int n, const float *y,
                             int ny, int sr, int rank, int iterations, int seed,
                             double mix, float *out, float *acts, int acap,
                             float *bases, int basisMode,
                             char *error) noexcept {
  try {
    auto a = buffer(n, sr, x), b = buffer(1, sr), u = buffer(1, sr),
         v = buffer(1, sr), w = buffer(1, sr);
    if (y)
      b = buffer(ny, sr, y);
    auto pair = [&](auto &p) {
      p.template get<0>() = a;
      p.template get<5>() = u;
      p.template get<6>() = v;
    };
    if (op == 0)
      run<NRTHPSSClient>([&](auto &p) {
        pair(p);
        p.template get<7>() = w;
      });
    if (op == 1)
      run<NRTSinesClient>(pair);
    if (op == 2)
      run<NRTTransientsClient>(pair);
    if (op == 3) {
      using namespace bufnmf;
      auto filters = std::make_shared<MemoryBufferAdaptor>(rank, 513, sr);
      if (basisMode == 2) {
        for (int k = 0; k < rank; k++)
          std::copy_n(bases + 513 * k, 513, filters->samps(k).begin());
      }
      if (y && basisMode != 2) {
        auto guide = buffer(1, sr);
        run<NMFClient>([&](auto &p) {
          p.template get<kSource>() = b;
          p.template get<kFilters>() = guide;
          p.template get<kRank>() = 1;
          p.template get<kIterations>() = iterations;
          p.template get<kRandomSeed>() = seed;
        });
        run<NMFClient>([&](auto &p) {
          p.template get<kSource>() = a;
          p.template get<kFilters>() = filters;
          p.template get<kRank>() = rank;
          p.template get<kIterations>() = iterations;
          p.template get<kRandomSeed>() = seed;
        });
        std::copy_n(guide->samps(0).begin(), 513, filters->samps(0).begin());
        basisMode = 1;
      }
      run<NMFClient>([&](auto &p) {
        p.template get<kFilters>() = filters;
        p.template get<kFiltersUpdate>() = basisMode;
        p.template get<kFFT>().setHop(256);
        p.template get<kSource>() = a;
        p.template get<kResynth>() = u;
        p.template get<kResynthMode>() = 1;
        p.template get<kEnvelopes>() = v;
        p.template get<kRank>() = rank;
        p.template get<kIterations>() = iterations;
        p.template get<kRandomSeed>() = seed;
      });
      if (u->numFrames() != n || u->numChans() != rank ||
          v->numFrames() != acap || v->numChans() != rank)
        throw std::runtime_error("Unexpected NMF output dimensions");
      for (int i = 0; i < rank; i++) {
        std::copy_n(filters->samps(i).begin(), 513, bases + i * 513);
        std::copy_n(u->samps(i).begin(), n, out + i * n);
        std::copy_n(v->samps(i).begin(), acap, acts + i * acap);
      }
      return true;
    }
    if (op == 6 || op == 7) {
      auto filters = buffer(1, sr), srcFilters = buffer(1, sr),
           envelopes = buffer(1, sr);
      auto learn = [&](Buffer audio, Buffer spectra, Buffer acts) {
        using namespace bufnmf;
        run<NMFClient>([&](auto &p) {
          p.template get<kSource>() = audio;
          p.template get<kFilters>() = spectra;
          p.template get<kEnvelopes>() = acts;
          p.template get<kRank>() = rank;
          p.template get<kRandomSeed>() = seed;
          p.template get<kIterations>() = iterations;
          p.template get<kFFT>().setHop(256);
        });
      };
      learn(b, filters, buffer(1, sr));
      if (op == 6) {
        using namespace nmffilter;
        stream<NMFFilterClient>(
            [&](auto &p) {
              p.template get<kFilterbuf>() = filters;
              p.template get<kIterations>() = iterations;
              p.template get<kRandomSeed>() = seed;
              p.template get<kFFT>().setHop(256);
            },
            x, n, sr, rank, out);
      } else {
        learn(a, srcFilters, envelopes);
        using namespace nmfmorph;
        stream<NMFMorphClient>(
            [&](auto &p) {
              p.template get<kSourceBuf>() = srcFilters;
              p.template get<kTargetBuf>() = filters;
              p.template get<kActBuf>() = envelopes;
              p.template get<kInterpolation>() = mix;
              p.template get<kRandomSeed>() = seed;
              p.template get<kFFT>().setHop(256);
            },
            x, n, sr, 1, out);
      }
      return true;
    }
    if (op == 4) {
      using namespace nmfcross;
      run<NMFCrossClient>([&](auto &p) {
        p.template get<kSource>() = b;
        p.template get<kTarget>() = a;
        p.template get<kOutput>() = u;
        p.template get<kIterations>() = iterations;
        p.template get<kRandomSeed>() = seed;
      });
    }
    if (op == 5)
      run<NRTAudioTransport>([&](auto &p) {
        p.template get<0>() = a;
        p.template get<5>() = b;
        p.template get<10>() = u;
        p.template get<11>() = mix;
      });
    if (u->numFrames() != n || (op < 3 && v->numFrames() != n))
      throw std::runtime_error("Unexpected output duration");
    std::copy_n(u->samps(0).begin(), n, out);
    if (op < 3)
      std::copy_n(v->samps(0).begin(), n, out + n);
    return true;
  } catch (const std::exception &ex) {
    std::snprintf(error, 256, "%s", ex.what());
  } catch (...) {
    std::snprintf(error, 256, "FluCoMa client failed");
  }
  return false;
}
