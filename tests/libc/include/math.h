#ifndef VB_MATH_H
#define VB_MATH_H

#define fabs(x) __builtin_fabs(x)
#define fabsf(x) __builtin_fabsf(x)
double floor(double x);
double pow(double x, double y);
double sqrt(double x);
double sin(double x);
double tan(double x);
double atan(double x);
float sinf(float x);
float tanf(float x);
float atanf(float x);
#endif
