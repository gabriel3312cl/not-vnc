#include <stdint.h>
#include <stddef.h>
void NAME(uint8_t *restrict y,const uint8_t *restrict p,size_t n){
  for(size_t i=0;i<n;i++) y[i]=(uint8_t)(((16*p[4*i]+157*p[4*i+1]+47*p[4*i+2]+128)>>8)+16);
}
