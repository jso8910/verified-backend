#ifndef VB_MATH_H
#define VB_MATH_H

#define fabs(x) __builtin_fabs(x)
#define fabsf(x) __builtin_fabsf(x)
float fminf(float x, float y);
float fmaxf(float x, float y);
double fmin(double x, double y);
double fmax(double x, double y);
double floor(double x);
double pow(double x, double y);
double sqrt(double x);
float sqrtf(float x);
double modf(double x, double *whole);
float modff(float x, float *whole);
double frexp(double x, int *exponent);
float frexpf(float x, int *exponent);
double fminimum(double x, double y);
float fminimumf(float x, float y);
double fmaximum(double x, double y);
float fmaximumf(float x, float y);
int canonicalize(double *result, const double *x);
int canonicalizef(float *result, const float *x);
double sin(double x);
double tan(double x);
double atan(double x);
float sinf(float x);
float tanf(float x);
float atanf(float x);
#endif
