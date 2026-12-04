// Adapter for the upstream real-time clients used by the offline CLI wrappers.
#include <algorithm>
#include <array>
#include <cmath>
#include <flucoma/clients/rt/ChromaClient.hpp>
#include <flucoma/clients/rt/MFCCClient.hpp>
#include <flucoma/clients/rt/SpectralShapeClient.hpp>
#include <flucoma/clients/rt/AmpGateClient.hpp>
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
  void run(const float *pcm, size_t length, double *sums, double *trajectory=nullptr) {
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
      if (trajectory && keep) {
        double *dst=trajectory+(j-window/hop)*32;
        std::copy(m.frame.begin(),m.frame.end(),dst);
        std::copy(c.frame.begin(),c.frame.end(),dst+13);
        std::copy(s.frame.begin(),s.frame.end(),dst+25);
      }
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

extern "C" bool ff_fluid_frames(void *p,const float *pcm,size_t n,double *out,size_t count) noexcept {
  if(count!=1+n/hop)return false;
  try {double sums[32];static_cast<Clients*>(p)->run(pcm,n,sums,out);return true;} catch(...){return false;}
}
extern "C" bool ff_fluid_gate(const float *pcm,size_t n,float *out,double db) noexcept {
  try {
    using namespace fluid;using namespace fluid::client;
    using Client=ampgate::AmpGateClient;
    ParameterSet<Client::ParamDescType> params{Client::getParameterDescriptors(), FluidDefaultAllocator()};
    params.get<ampgate::kOnThreshold>()=db;params.get<ampgate::kOffThreshold>()=db-6;
    FluidContext ctx{hop,FluidDefaultAllocator()};Client gate(params,ctx);gate.sampleRate(44100);
    const size_t latency=gate.latency();
    std::array<float,hop> input{},output{};
    std::vector<HostVector<float>> src{HostVector<float>(input.data(),0,hop)},dst{HostVector<float>(output.data(),0,hop)};
    for(size_t at=0;at<n+latency;at+=hop){
      for(size_t i=0;i<hop;++i)input[i]=at+i<n?pcm[at+i]:0.f;
      gate.process(src,dst,ctx);
      for(size_t i=0;i<hop;++i)if(at+i>=latency && at+i-latency<n)out[at+i-latency]=output[i];
    }
    return true;
  }catch(...){return false;}
}

#include <flucoma/algorithms/util/Stats.hpp>
extern "C" bool ff_fluid_stats(double *x,size_t n,double *out) noexcept {
  if(!n)return false;
  try{Eigen::Map<Eigen::ArrayXd> input(x,n);
    auto result=fluid::algorithm::Stats().process(input,0.,0.5,1.);
    std::copy(result.data(),result.data()+7,out);return true;
  }catch(...){return false;}
}

#include <flucoma/clients/rt/NoveltySliceClient.hpp>
#include <flucoma/clients/rt/TransientSliceClient.hpp>
namespace {
template<class Client>
void spikes(const float *pcm,size_t n,float *out, fluid::client::ParameterSet<typename Client::ParamDescType>& params){
  using namespace fluid;using namespace fluid::client;
  constexpr size_t block=64;
  FluidContext ctx{block,FluidDefaultAllocator()};Client c(params,ctx);c.sampleRate(44100);c.reset(ctx);
  const size_t delay=c.latency();bool before=false;
  std::array<float,block> in{},res{};
  std::vector<HostVector<float>> src{HostVector<float>(in.data(),0,block)},dst{HostVector<float>(res.data(),0,block)};
  for(size_t k=0;k<n+delay;k+=block){
    for(size_t i=0;i<block;++i) in[i]=i+k<n?pcm[i+k]:0;
    c.process(src,dst,ctx);
    for(size_t i=0;i<block;++i){size_t t=i+k;if(t<delay){before|=res[i]>0;}else if(t-delay<n){out[t-delay]=res[i];}}
  }
  if(before&&n)out[0]=1;
}
}
extern "C" bool ff_fluid_spikes(const float *pcm,size_t n,float *out,double scale,bool novelty) noexcept{
  try {
    using namespace fluid;
    using namespace fluid::client;
    if (novelty) {
      using Client = noveltyslice::NoveltySliceClient;
      ParameterSet<Client::ParamDescType> params{Client::getParameterDescriptors(), FluidDefaultAllocator()};
      params.get<noveltyslice::kFFT>().setHop(256);
      params.get<noveltyslice::kThreshold>() = 0.15 * scale;
      spikes<Client>(pcm, n, out, params);
    } else {
      using Client = transientslice::TransientSliceClient;
      ParameterSet<Client::ParamDescType> params{Client::getParameterDescriptors(), FluidDefaultAllocator()};
      params.get<transientslice::kThreshFwd>() = scale;
      params.get<transientslice::kThreshBack>() = 0.5 * scale;
      params.get<transientslice::kMinSeg>() = 50;
      spikes<Client>(pcm, n, out, params);
    }
    return true;
  } catch (...) { return false; }
}
