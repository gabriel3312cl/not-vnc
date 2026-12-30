#include <VideoToolbox/VideoToolbox.h>
#include <dispatch/dispatch.h>
#include <pthread.h>
#include <time.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define W 3840
#define H 2160
void copy_asm(void*,const void*,size_t);
void luma_asm(uint8_t*,const uint8_t*,size_t);
void luma_c_O3(uint8_t*,const uint8_t*,size_t);
void luma_c_scalar(uint8_t*,const uint8_t*,size_t);
static double now(){return clock_gettime_nsec_np(CLOCK_UPTIME_RAW)/1e6;}
static int cmp(const void*a,const void*b){double d=*(double*)a-*(double*)b;return (d>0)-(d<0);}
static void rep(const char*n,double*t,int c){qsort(t,c,sizeof*t,cmp);printf("%-34s mediana %7.3f ms  p95 %7.3f ms\n",n,t[c/2],t[(int)(c*.95)]);}
#define N 300
static double T[N];
#define RUN(name,code) do{for(int k=0;k<20;k++){code;}for(int k=0;k<N;k++){double a=now();code;T[k]=now()-a;}rep(name,T,N);}while(0)
static uint32_t rnd(uint32_t x){x^=x>>16;x*=0x45d9f3b;x^=x>>16;x*=0x45d9f3b;return x^(x>>16);}
// patron parecido a texto con desplazamiento vertical
static void draw(uint8_t*p,size_t s,int off){for(int y=0;y<H;y++){uint32_t*r=(uint32_t*)(p+y*s);int yy=y+off;for(int x=0;x<W;x++){
  int ink=(yy%36)<24&&(x%18)<14&&(rnd((x/18)*7919+(yy/36)*104729)%5)&&(rnd((x/3)+(yy/3)*4001)&1);
  r[x]=ink?0xff202428:0xfff8f8f8;}}}
static dispatch_semaphore_t sem;static double tdone;static size_t bytes;static OSStatus cbst;
static void cb(void*a,void*b,OSStatus st,VTEncodeInfoFlags f,CMSampleBufferRef s){tdone=now();cbst=st;bytes=s?CMSampleBufferGetTotalSampleSize(s):0;dispatch_semaphore_signal(sem);}
static void num(VTCompressionSessionRef s,CFStringRef k,int v){CFNumberRef n=CFNumberCreate(0,kCFNumberIntType,&v);OSStatus e=VTSessionSetProperty(s,k,n);if(e)printf("  aviso propiedad: %d\n",(int)e);CFRelease(n);}
static void enc(const char*name,int lowlat,int mbps){
  const void*k[2]={kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder,kVTVideoEncoderSpecification_EnableLowLatencyRateControl};
  const void*v[2]={kCFBooleanTrue,kCFBooleanTrue};
  CFDictionaryRef spec=CFDictionaryCreate(0,k,v,lowlat?2:1,&kCFTypeDictionaryKeyCallBacks,&kCFTypeDictionaryValueCallBacks);
  VTCompressionSessionRef s;OSStatus e=VTCompressionSessionCreate(0,W,H,kCMVideoCodecType_HEVC,spec,0,0,cb,0,&s);
  if(e){printf("%s: no disponible (%d)\n",name,(int)e);return;}
  VTSessionSetProperty(s,kVTCompressionPropertyKey_RealTime,kCFBooleanTrue);
  VTSessionSetProperty(s,kVTCompressionPropertyKey_AllowFrameReordering,kCFBooleanFalse);
  num(s,kVTCompressionPropertyKey_AverageBitRate,mbps*1000000);num(s,kVTCompressionPropertyKey_ExpectedFrameRate,60);num(s,kVTCompressionPropertyKey_MaxKeyFrameInterval,100000);
  VTCompressionSessionPrepareToEncodeFrames(s);
  CFDictionaryRef io=CFDictionaryCreate(0,0,0,0,&kCFTypeDictionaryKeyCallBacks,&kCFTypeDictionaryValueCallBacks);
  const void*ak[1]={kCVPixelBufferIOSurfacePropertiesKey},*av[1]={io};CFDictionaryRef at=CFDictionaryCreate(0,ak,av,1,&kCFTypeDictionaryKeyCallBacks,&kCFTypeDictionaryValueCallBacks);
  CVPixelBufferRef pb[8];for(int i=0;i<8;i++){CVPixelBufferCreate(0,W,H,kCVPixelFormatType_32BGRA,at,&pb[i]);CVPixelBufferLockBaseAddress(pb[i],0);draw(CVPixelBufferGetBaseAddress(pb[i]),CVPixelBufferGetBytesPerRow(pb[i]),i*10);CVPixelBufferUnlockBaseAddress(pb[i],0);}
  double sz=0;int ok=0,bad=0;double next=now();
  for(int i=0;i<N+30;i++){double d=next-now();if(d>0)usleep(d*1000);next+=1000./60;
    double a=now();e=VTCompressionSessionEncodeFrame(s,pb[i%8],CMTimeMake(i,60),CMTimeMake(1,60),0,0,0);
    if(e){bad++;continue;}
    if(dispatch_semaphore_wait(sem,dispatch_time(DISPATCH_TIME_NOW,1000000000))){bad++;continue;}
    if(cbst||!bytes){bad++;continue;}
    if(i>=30){T[ok++]=tdone-a;sz+=bytes;}}
  if(ok){rep(name,T,ok);printf("    frames ok %d, fallidos %d, promedio %.0f KB/frame = %.0f Mbps\n",ok,bad,sz/ok/1000,sz/ok*8*60/1e6);}else printf("%s: ningun frame\n",name);
  VTCompressionSessionInvalidate(s);for(int i=0;i<8;i++)CVPixelBufferRelease(pb[i]);}
int main(){pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE,0);sem=dispatch_semaphore_create(0);
  size_t px=W*H,b=px*4;uint8_t*s,*d,*y1,*y2,*y3;posix_memalign((void**)&s,16384,b);posix_memalign((void**)&d,16384,b);y1=malloc(px);y2=malloc(px);y3=malloc(px);
  for(size_t i=0;i<b/4;i++)((uint32_t*)s)[i]=rnd(i);memset(d,1,b);
  copy_asm(d,s,b);luma_asm(y1,s,px);luma_c_O3(y2,s,px);luma_c_scalar(y3,s,px);
  printf("Validacion: copia %s, luma asm==C %s\n",memcmp(s,d,b)?"MAL":"ok",memcmp(y1,y2,px)||memcmp(y1,y3,px)?"MAL":"ok");
  RUN("Copia 4K memcpy",memcpy(d,s,b));RUN("Copia 4K ensamblador",copy_asm(d,s,b));
  RUN("Luma 4K C sin vectorizar",luma_c_scalar(y3,s,px));RUN("Luma 4K C -O3",luma_c_O3(y2,s,px));RUN("Luma 4K ensamblador",luma_asm(y1,s,px));
  enc("HEVC HW 4K baja latencia 150M",1,150);enc("HEVC HW 4K normal 150M",0,150);}
