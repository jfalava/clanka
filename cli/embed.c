/* ONNX Runtime as cli/core/embed.blood needs it: one text's tokens in, the mean
   of their vectors out. */
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include "onnxruntime_c_api.h"

typedef struct {
  OrtSession *session;
  OrtMemoryInfo *memory;
  int types; /* the model also wants token_type_ids */
} Model;

static const OrtApi *ort(void) { return OrtGetApiBase()->GetApi(22); }

/* Says why in `err` and lets the status go. Whether there was one. */
static int failed(OrtStatus *status, char *err, size_t cap) {
  if (!status) return 0;
  snprintf(err, cap, "%s", ort()->GetErrorMessage(status));
  ort()->ReleaseStatus(status);
  return 1;
}

/* The model at `path`, or 0 with the reason in `err`. It lasts as long as the
   process, and several threads may run it at once. */
uint64_t clanka_embed_open(const char *path, char *err, size_t cap) {
  const OrtApi *o = ort();
  if (!o) { snprintf(err, cap, "this ONNX Runtime is too old"); return 0; }
  static OrtEnv *env; /* CreateEnv hands every caller the process's one */
  OrtEnv *made = NULL;
  OrtSessionOptions *options = NULL;
  OrtAllocator *names = NULL;
  Model *m = calloc(1, sizeof *m);
  size_t inputs = 0;
  if (!m) { snprintf(err, cap, "out of memory"); return 0; }
  int bad = failed(o->CreateEnv(ORT_LOGGING_LEVEL_WARNING, "clanka", &made), err, cap);
  if (!bad) env = made;
  bad = bad || failed(o->CreateSessionOptions(&options), err, cap)
      || failed(o->SetSessionGraphOptimizationLevel(options, ORT_ENABLE_LAYOUT), err, cap)
      /* As the Rust engine's binding always asked. On a Mac it moves the model off the
         CPU's kernels, whose vectors are 0.01 away in cosine: without it, what is asked
         no longer lies where the memories stored so far do. */
      || failed(o->SessionOptionsSetEpSelectionPolicy(options, OrtExecutionProviderDevicePolicy_MAX_EFFICIENCY), err, cap)
      /* One short text on a small model: more threads only burn time in step. */
      || failed(o->SetIntraOpNumThreads(options, 1), err, cap)
      || failed(o->CreateSession(env, path, options, &m->session), err, cap)
      || failed(o->CreateCpuMemoryInfo(OrtArenaAllocator, OrtMemTypeDefault, &m->memory), err, cap)
      || failed(o->GetAllocatorWithDefaultOptions(&names), err, cap)
      || failed(o->SessionGetInputCount(m->session, &inputs), err, cap);
  for (size_t i = 0; !bad && i < inputs; i++) {
    char *name = NULL;
    bad = failed(o->SessionGetInputName(m->session, i, names, &name), err, cap);
    if (!bad) {
      if (!strcmp(name, "token_type_ids")) m->types = 1;
      bad = failed(o->AllocatorFree(names, name), err, cap);
    }
  }
  if (options) o->ReleaseSessionOptions(options);
  if (!bad) return (uint64_t)(uintptr_t)m;
  if (m->memory) o->ReleaseMemoryInfo(m->memory);
  if (m->session) o->ReleaseSession(m->session);
  free(m);
  return 0;
}

/* The mean of what the model says of `n` tokens, into `out`. How many numbers
   that is, or -1 with the reason in `err`. */
int64_t clanka_embed_mean(uint64_t model, const int64_t *ids, size_t n, float *out, size_t room, char *err, size_t cap) {
  const OrtApi *o = ort();
  Model *m = (Model *)(uintptr_t)model;
  const char *const inputs[] = {"input_ids", "attention_mask", "token_type_ids"};
  const char *const outputs[] = {"last_hidden_state"};
  const int64_t shape[] = {1, (int64_t)n};
  int64_t *mask = malloc(n * sizeof *mask), *types = calloc(n, sizeof *types);
  OrtValue *in[3] = {0}, *answer = NULL;
  OrtTensorTypeAndShapeInfo *info = NULL;
  int64_t dims[3] = {0}, got = -1;
  size_t rank = 0;
  float *of = NULL;
  if (!mask || !types) { snprintf(err, cap, "out of memory"); goto done; }
  for (size_t i = 0; i < n; i++) mask[i] = 1;
  int64_t *data[] = {(int64_t *)ids, mask, types};
  for (int i = 0; i < 2 + m->types; i++)
    if (failed(o->CreateTensorWithDataAsOrtValue(m->memory, data[i], n * sizeof(int64_t), shape, 2, ONNX_TENSOR_ELEMENT_DATA_TYPE_INT64, &in[i]), err, cap)) goto done;
  if (failed(o->Run(m->session, NULL, inputs, (const OrtValue *const *)in, 2 + m->types, outputs, 1, &answer), err, cap)
      || failed(o->GetTensorTypeAndShape(answer, &info), err, cap)
      || failed(o->GetDimensionsCount(info, &rank), err, cap)) goto done;
  if (rank != 3) { snprintf(err, cap, "the model answers in %zu dimensions, not 3", rank); goto done; }
  if (failed(o->GetDimensions(info, dims, 3), err, cap)
      || failed(o->GetTensorMutableData(answer, (void **)&of), err, cap)) goto done;
  if (dims[1] != (int64_t)n || dims[2] <= 0 || (size_t)dims[2] > room) { snprintf(err, cap, "the model's answer is of the wrong size"); goto done; }
  got = dims[2];
  for (int64_t d = 0; d < got; d++) {
    float sum = 0;
    for (size_t i = 0; i < n; i++) sum += of[i * got + d];
    out[d] = sum / (float)n;
  }
done:
  if (info) o->ReleaseTensorTypeAndShapeInfo(info);
  if (answer) o->ReleaseValue(answer);
  for (int i = 0; i < 3; i++) if (in[i]) o->ReleaseValue(in[i]);
  free(mask);
  free(types);
  return got;
}
