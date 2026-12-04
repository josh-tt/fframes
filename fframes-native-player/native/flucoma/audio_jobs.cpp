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
template <class C> using Params = ParameterSet<typename C::ParamDescType>;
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
static bool process_audio(int op, const float *x, int n, const float *y, int ny,
                          int sr, int rank, int iterations, int seed,
                          double mix, float *out, float *acts, int acap,
                          float *bases, int basisMode, char *error) noexcept {
  try {
    auto a = buffer(n, sr, x), b = buffer(1, sr), u = buffer(1, sr),
         v = buffer(1, sr), w = buffer(1, sr);
    if (y)
      b = buffer(ny, sr, y);
    if (op == 0)
      run<NRTHPSSClient>([&](Params<NRTHPSSClient> &p) {
        p.get<0>() = a;
        p.get<5>() = u;
        p.get<6>() = v;
        p.get<7>() = w;
      });
    if (op == 1)
      run<NRTSinesClient>([&](Params<NRTSinesClient> &p) {
        p.get<0>() = a;
        p.get<5>() = u;
        p.get<6>() = v;
      });
    if (op == 2)
      run<NRTTransientsClient>([&](Params<NRTTransientsClient> &p) {
        p.get<0>() = a;
        p.get<5>() = u;
        p.get<6>() = v;
      });
    if (op == 3) {
      using namespace bufnmf;
      auto filters = std::make_shared<MemoryBufferAdaptor>(rank, 513, sr);
      if (basisMode == 2) {
        for (int k = 0; k < rank; k++)
          std::copy_n(bases + 513 * k, 513, filters->samps(k).begin());
      }
      if (y && basisMode != 2) {
        auto guide = buffer(1, sr);
        run<NMFClient>([&](Params<NMFClient> &p) {
          p.get<kSource>() = b;
          p.get<kFilters>() = guide;
          p.get<kRank>() = 1;
          p.get<kIterations>() = iterations;
          p.get<kRandomSeed>() = seed;
        });
        run<NMFClient>([&](Params<NMFClient> &p) {
          p.get<kSource>() = a;
          p.get<kFilters>() = filters;
          p.get<kRank>() = rank;
          p.get<kIterations>() = iterations;
          p.get<kRandomSeed>() = seed;
        });
        std::copy_n(guide->samps(0).begin(), 513, filters->samps(0).begin());
        basisMode = 1;
      }
      run<NMFClient>([&](Params<NMFClient> &p) {
        p.get<kFilters>() = filters;
        p.get<kFiltersUpdate>() = basisMode;
        p.get<kFFT>().setHop(256);
        p.get<kSource>() = a;
        p.get<kResynth>() = u;
        p.get<kResynthMode>() = 1;
        p.get<kEnvelopes>() = v;
        p.get<kRank>() = rank;
        p.get<kIterations>() = iterations;
        p.get<kRandomSeed>() = seed;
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
        run<NMFClient>([&](Params<NMFClient> &p) {
          p.get<kSource>() = audio;
          p.get<kFilters>() = spectra;
          p.get<kEnvelopes>() = acts;
          p.get<kRank>() = rank;
          p.get<kRandomSeed>() = seed;
          p.get<kIterations>() = iterations;
          p.get<kFFT>().setHop(256);
        });
      };
      learn(b, filters, buffer(1, sr));
      if (op == 6) {
        using namespace nmffilter;
        stream<NMFFilterClient>(
            [&](Params<NMFFilterClient> &p) {
              p.get<kFilterbuf>() = filters;
              p.get<kIterations>() = iterations;
              p.get<kRandomSeed>() = seed;
              p.get<kFFT>().setHop(256);
            },
            x, n, sr, rank, out);
      } else {
        learn(a, srcFilters, envelopes);
        using namespace nmfmorph;
        stream<NMFMorphClient>(
            [&](Params<NMFMorphClient> &p) {
              p.get<kSourceBuf>() = srcFilters;
              p.get<kTargetBuf>() = filters;
              p.get<kActBuf>() = envelopes;
              p.get<kInterpolation>() = mix;
              p.get<kRandomSeed>() = seed;
              p.get<kFFT>().setHop(256);
            },
            x, n, sr, 1, out);
      }
      return true;
    }
    if (op == 4) {
      using namespace nmfcross;
      run<NMFCrossClient>([&](Params<NMFCrossClient> &p) {
        p.get<kSource>() = b;
        p.get<kTarget>() = a;
        p.get<kOutput>() = u;
        p.get<kIterations>() = iterations;
        p.get<kRandomSeed>() = seed;
      });
    }
    if (op == 5)
      run<NRTAudioTransport>([&](Params<NRTAudioTransport> &p) {
        p.get<0>() = a;
        p.get<5>() = b;
        p.get<10>() = u;
        p.get<11>() = mix;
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

extern "C" bool ff_audio_job(int op, const float *x, int n, const float *y,
                             int ny, int sr, int rank, int iterations, int seed,
                             double mix, float *out, float *acts, int acap,
                             float *bases, int basisMode,
                             char *error) noexcept {
  return process_audio(op, x, n, y, ny, sr, rank, iterations, seed, mix, out,
                       acts, acap, bases, basisMode, error);
}
