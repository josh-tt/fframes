// Optional offline corpus operations. Rust validates sizes and owns all output
// buffers.
#include <algorithm>
#include <flucoma/algorithms/public/DataSetQuery.hpp>
#include <flucoma/algorithms/public/KDTree.hpp>
#include <memory>
#include <numeric>
#include <string>
// This pinned EigenRandom.hpp defines two non-inline template specializations.
// flucoma-sys also emits them. Give this translation unit its own spelling.
#define DefaultRange FFramesCorpusDefaultRange
#include <flucoma/algorithms/public/KMeans.hpp>
#undef DefaultRange
#include <flucoma/algorithms/public/KNNClassifier.hpp>
#include <flucoma/algorithms/public/KNNRegressor.hpp>
#include <flucoma/algorithms/public/PCA.hpp>
#include <flucoma/algorithms/public/Standardization.hpp>

namespace {
using namespace fluid;
using namespace fluid::algorithm;
using DS = FluidDataSet<std::string, double, 1>;
struct Corpus {
  RealMatrix raw, z;
  Standardization scaler;
  DS points;
  std::unique_ptr<KDTree> tree;
  Corpus(const double *x, int n, int d, double *means, double *scales,
         double *normalized, bool restore)
      : raw(n, d), z(n, d), points(d) {
    std::copy_n(x, n * d, raw.data());
    RealVector mu(d), sd(d);
    if (restore) {
      std::copy_n(means, d, mu.data());
      std::copy_n(scales, d, sd.data());
      scaler.init(mu, sd);
    } else {
      scaler.init(raw);
    }
    scaler.process(raw, z);
    scaler.getMean(mu);
    scaler.getStd(sd);
    std::copy_n(mu.data(), d, means);
    std::copy_n(sd.data(), d, scales);
    std::copy_n(z.data(), n * d, normalized);
    FluidTensor<std::string, 1> ids(n);
    for (int i = 0; i < n; i++)
      ids(i) = std::to_string(i);
    points = DS(ids, z);
    tree = std::make_unique<KDTree>(points);
  }
};
} // namespace
extern "C" void *ff_corpus_fit(const double *x, int n, int d, double *mu,
                               double *sd, double *z, bool restore) noexcept {
  try {
    return new Corpus(x, n, d, mu, sd, z, restore);
  } catch (...) {
    return nullptr;
  }
}
extern "C" void ff_corpus_free(void *h) noexcept {
  delete static_cast<Corpus *>(h);
}
extern "C" bool ff_corpus_knn(void *h, int row, int k, int *ids,
                              double *dist) noexcept {
  try {
    auto &c = *static_cast<Corpus *>(h);
    auto r = c.tree->kNearest(c.z.row(row), k);
    if (r.first.size() != static_cast<size_t>(k))
      return false;
    for (int i = 0; i < k; i++) {
      ids[i] = std::stoi(*r.second[i]);
      dist[i] = r.first[i];
    }
    return true;
  } catch (...) {
    return false;
  }
}
extern "C" int ff_corpus_filter(void *h, int col, int op, double value,
                                int *ids) noexcept {
  try {
    auto &c = *static_cast<Corpus *>(h);
    static const char *ops[] = {"==", "!=", "<", "<=", ">", ">="};
    DS raw(c.points.getIds(), c.raw), empty(0), out(1);
    DataSetQuery q;
    q.addColumn(col);
    q.addCondition(col, ops[op], value, true);
    q.process(raw, empty, out);
    for (int i = 0; i < out.size(); i++)
      ids[i] = std::stoi(out.getIds()(i));
    return static_cast<int>(out.size());
  } catch (...) {
    return -1;
  }
}
// One worker owns each handle. Fits are deterministic; externally supplied
// prediction points are standardized using the training corpus, never included
// in the fit.
extern "C" bool ff_corpus_predict(void *h, int method, int k, const int *rows,
                                  const double *targets, int count,
                                  const double *query, int nq, int width,
                                  double *out) noexcept {
  try {
    auto &c = *static_cast<Corpus *>(h);
    int d = static_cast<int>(c.z.cols());
    RealMatrix in(nq, d), z(nq, d);
    std::copy_n(query, nq * d, in.data());
    c.scaler.process(in, z);
    if (method == 0) {
      KMeans m;
      m.train(c.points, k, 100, KMeans::InitMethod::randomPoint, 42);
      for (int i = 0; i < nq; i++)
        out[i] = static_cast<double>(m.vq(z.row(i)));
    } else if (method == 1) {
      PCA m;
      m.init(c.z);
      RealMatrix result(nq, width);
      m.process(z, result, width);
      std::copy_n(result.data(), nq * width, out);
    } else {
      RealMatrix exemplars(count, d), targets_matrix(count, 1);
      FluidTensor<std::string, 1> ids(count);
      FluidTensor<std::string, 2> names(count, 1);
      RealVector val(1);
      for (int j = 0; j < count; j++) {
        ids(j) = std::to_string(rows[j]);
        exemplars.row(j) <<= c.z.row(rows[j]);
        targets_matrix(j, 0) = targets[j];
        if (method == 2)
          names(j, 0) = std::to_string(static_cast<int>(targets[j]));
      }
      DS train(ids, exemplars), ys(ids, targets_matrix);
      FluidDataSet<std::string, std::string, 1> labels(ids, names);
      KDTree tree(train);
      for (int i = 0; i < nq; i++) {
        if (method == 2) {
          out[i] = std::stoi(
              KNNClassifier().predict(tree, z.row(i), labels, 1, false));
        } else {
          KNNRegressor().predict(tree, ys, z.row(i), val, k, false);
          out[i] = val(0);
        }
      }
    }
    return true;
  } catch (...) {
    return false;
  }
}

// Descriptor pages, never audio clips. One buffer channel per selected feature.
#include <flucoma/clients/common/MemoryBufferAdaptor.hpp>
#include <flucoma/clients/nrt/BufFlattenClient.hpp>
extern "C" bool ff_corpus_flatten(const double *x, int rows, int cols,
                                  bool byColumn, float *out) noexcept {
  try {
    using namespace fluid::client;
    using namespace fluid::client::bufflatten;
    FluidContext context;
    ParameterSet<BufFlattenClient::ParamDescType> params{
        BufFlattenClient::getParameterDescriptors(), FluidDefaultAllocator()};
    auto source = std::make_shared<MemoryBufferAdaptor>(cols, rows, 44100);
    auto dest = std::make_shared<MemoryBufferAdaptor>(1, 1, 44100);
    for (int col = 0; col < cols; ++col) {
      auto values = source->samps(col);
      for (int row = 0; row < rows; ++row)
        values(row) = static_cast<float>(x[row * cols + col]);
    }
    params.get<kSource>() = source;
    params.get<kDest>() = dest;
    params.get<kAxis>() = byColumn ? 0 : 1;
    BufFlattenClient client(params, context);
    if (!client.process<float>(context).ok())
      return false;
    auto values = dest->samps(0);
    for (int i = 0; i < rows * cols; ++i)
      out[i] = values(i);
    return true;
  } catch (...) {
    return false;
  }
}
